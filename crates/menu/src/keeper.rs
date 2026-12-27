//! Keeps one helper ready. What the helper does cannot be trusted to end: if it does not answer in time it is ended, and a new one is
//! started. After an entry was carried out in it, it is left alone with what came out of that, and there is a new one, too.
use crate::entry::{Ask, Say};
use crate::pidl::What;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::System::Threading::{CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW};

/// Until an answer has to be there. The person has long been given the menu of Windows by then.
pub const ANSWER: Duration = Duration::from_secs(5);
/// So long only something that is wrong takes.
const SLOW: Duration = Duration::from_secs(1);
/// The first time everything is loaded from the disk.
const FIRST: Duration = Duration::from_secs(30);
/// So many menus and then a fresh one, as what others wrote may leak.
const MENUS: u32 = 12;
/// So often in a row it may fail before it is left alone for a while.
const STRIKES: u32 = 3;
const REST: Duration = Duration::from_secs(60);

/// Hears what a helper says, by its number. `None` at its end. On a thread of its own.
pub type Hear = Arc<dyn Fn(u64, Option<Say>) + Send + Sync>;

struct Kid {
    id: u64,
    child: Child,
    to: Sender<Ask>,
    /// Questions without an answer, and since when the oldest one waits.
    open: u32,
    since: Instant,
    ready: bool,
    menus: u32,
}
/// One that was given something to carry out while it still owed an answer. It hears of it only once that has come: if it hangs, what
/// was chosen must not happen at some later time.
struct Owing {
    kid: Kid,
    then: Ask,
    /// It was ended, and only its end has to be heard of.
    over: bool,
}
pub struct Keeper {
    program: PathBuf,
    env: Vec<(String, String)>,
    /// Asked for once by every new one.
    warm: Vec<What>,
    hear: Hear,
    kid: Option<Kid>,
    owing: Vec<Owing>,
    last: u64,
    strikes: u32,
    rest: Option<Instant>,
}
impl Keeper {
    pub fn new(program: PathBuf, env: Vec<(String, String)>, warm: Vec<What>, hear: Hear) -> Keeper {
        Keeper { program, env, warm, hear, kid: None, owing: vec![], last: 0, strikes: 0, rest: None }
    }
    /// Have one ready.
    pub fn need(&mut self) -> bool {
        if self.kid.is_some() {
            return true;
        }
        if self.rest.is_some_and(|r| Instant::now() < r) {
            return false;
        }
        self.rest = None;
        self.last += 1;
        self.kid = self.start(self.last).ok();
        self.kid.is_some()
    }
    fn start(&self, id: u64) -> std::io::Result<Kid> {
        let mut c = Command::new(&self.program);
        c.arg(crate::helper::WORD).envs(self.env.iter().cloned()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        // Outside of the job of Core: what the person opens from a menu stays when Core ends. Not every job allows that.
        let mut child = c.creation_flags((CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB).0).spawn().or_else(|_| c.creation_flags(CREATE_NO_WINDOW.0).spawn())?;
        let (mut input, output) = (child.stdin.take().expect("it is piped"), child.stdout.take().expect("it is piped"));
        let (to, asks) = channel::<Ask>();
        // One that hangs does not read either, and we must not wait for it.
        std::thread::spawn(move || {
            for a in asks {
                let Ok(mut line) = serde_json::to_string(&a) else { continue };
                line.push('\n');
                if input.write_all(line.as_bytes()).is_err() {
                    break;
                }
            }
        });
        let hear = self.hear.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else { break };
                // Whatever else a handler writes there is not for us.
                if let Ok(say) = serde_json::from_str(&line) {
                    hear(id, Some(say));
                }
            }
            hear(id, None);
        });
        let _ = to.send(Ask::Warm { things: self.warm.clone() });
        Ok(Kid { id, child, to, open: 1, since: Instant::now(), ready: false, menus: 0 })
    }
    /// False: there is none, and there will be no answer.
    pub fn ask(&mut self, a: Ask) -> bool {
        if matches!(a, Ask::Drop { .. }) {
            return self.kid.as_ref().is_some_and(|k| k.to.send(a).is_ok());
        }
        // The person has gone on to the next menu, and the last one still is not there: that one hangs.
        if matches!(a, Ask::Load { .. }) && self.kid.as_ref().is_some_and(|k| k.ready && k.open > 0 && k.since.elapsed() > SLOW) {
            self.lose();
        }
        if !self.need() {
            return false;
        }
        let Some(k) = &mut self.kid else { return false };
        k.menus += matches!(a, Ask::Load { .. }) as u32;
        if k.open == 0 {
            k.since = Instant::now();
        }
        k.open += 1;
        k.to.send(a).is_ok()
    }
    /// Carry something out. That one is on its own then; its number tells who says that it is done.
    pub fn act(&mut self, a: Ask) -> Option<u64> {
        let k = self.kid.take()?;
        if k.open > 0 {
            let id = k.id;
            self.owing.push(Owing { kid: k, then: a, over: false });
            self.need();
            return Some(id);
        }
        let sent = k.to.send(a).is_ok();
        self.need();
        // With the last sender its input ends, and so does the helper once nothing of it is left.
        sent.then_some(k.id)
    }
    /// Whether one that is to carry something out has not even begun. What it says until then belongs to an older question.
    pub fn owes(&self, id: u64) -> bool {
        self.owing.iter().any(|o| o.kid.id == id)
    }
    /// Take in what was heard. False if it comes from one that is not in use any more.
    pub fn heard(&mut self, id: u64, say: &Option<Say>) -> bool {
        if let Some(i) = self.owing.iter().position(|o| o.kid.id == id) {
            let o = &mut self.owing[i];
            o.kid.open = o.kid.open.saturating_sub(1);
            if say.is_none() || (o.kid.open == 0 && !o.over) {
                let Owing { mut kid, then, over } = self.owing.swap_remove(i);
                if say.is_some() && !over {
                    let _ = kid.to.send(then);
                } else {
                    let _ = kid.child.wait();
                }
            }
            return false;
        }
        let Some(k) = self.kid.as_mut().filter(|k| k.id == id) else { return false };
        if say.is_some() {
            (k.open, k.since, k.ready) = (k.open.saturating_sub(1), Instant::now(), true);
            if matches!(say, Some(Say::Menu { .. })) {
                self.strikes = 0;
            }
        } else {
            self.lose();
        }
        true
    }
    /// The menu is closed: a good moment for a fresh one.
    pub fn renew(&mut self) {
        if self.kid.as_ref().is_some_and(|k| k.menus >= MENUS && k.open == 0) {
            self.kid = None;
            self.need();
        }
    }
    fn lose(&mut self) {
        if let Some(mut k) = self.kid.take() {
            let _ = k.child.kill();
            let _ = k.child.wait();
        }
        self.strikes += 1;
        if self.strikes >= STRIKES {
            (self.strikes, self.rest) = (0, Some(Instant::now() + REST));
        } else {
            self.need();
        }
    }
    /// Ends one that hangs. Returns when to look again.
    pub fn tick(&mut self, now: Instant) -> Option<Instant> {
        for o in self.owing.iter_mut().filter(|o| !o.over && now >= o.kid.since + ANSWER) {
            // Its end is heard like that of any other, and with it that nothing was carried out.
            o.over = true;
            let _ = o.kid.child.kill();
        }
        let owing = self.owing.iter().filter(|o| !o.over).map(|o| o.kid.since + ANSWER).min();
        let until = |k: &Kid| k.since + if k.ready { ANSWER } else { FIRST };
        if self.kid.as_ref().is_some_and(|k| k.open > 0 && now >= until(k)) {
            self.lose();
        }
        let next = self.kid.as_ref().filter(|k| k.open > 0).map(until);
        next.into_iter().chain(owing).min()
    }
    pub fn process(&self) -> Option<u32> {
        self.kid.as_ref().map(|k| k.child.id())
    }
    /// The first questions were answered.
    pub fn is_warm(&self) -> bool {
        self.kid.as_ref().is_some_and(|k| k.ready && k.open == 0)
    }
    pub fn stop(&mut self) {
        // One that is at something would not see that its input has ended.
        if let Some(mut k) = self.kid.take().filter(|k| k.open > 0) {
            let _ = k.child.kill();
            let _ = k.child.wait();
        }
    }
}
impl Drop for Keeper {
    fn drop(&mut self) {
        self.stop();
        for mut o in self.owing.drain(..) {
            let _ = o.kid.child.kill();
            let _ = o.kid.child.wait();
        }
    }
}
