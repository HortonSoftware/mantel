//! The jobs as the window sees them, and the list of what can be taken back.
use super::deed::{any, label, tidy, Deed};
use super::engine::WORD;
use super::exact::says;
use super::wire::{read_note, write_order, How, Note, Order, STOP};
use super::{Job, State, Task, Work};
use crate::lock;
use crate::seen::Told;
use std::collections::VecDeque;
use std::io::{BufReader, ErrorKind, Write};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, HWND};
use windows::Win32::System::Threading::{CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};

/// More than anybody takes back.
const MOST: usize = 50;

/// Each thing that can be taken back has another number.
static NEXT: AtomicU64 = AtomicU64::new(1);

struct Past {
    number: u64,
    label: String,
    deeds: Vec<Deed>,
}
#[derive(Default)]
struct List(Mutex<VecDeque<Past>>);
impl List {
    fn add(&self, label: String, deeds: Vec<Deed>) -> Option<u64> {
        any(&deeds).then(|| {
            let number = NEXT.fetch_add(1, SeqCst);
            let mut all = lock(&self.0);
            all.push_back(Past { number, label, deeds });
            if all.len() > MOST {
                all.pop_front();
            }
            number
        })
    }
}
/// Jobs done by processes of their own.
pub struct Real {
    program: PathBuf,
    env: Vec<(String, String)>,
    list: Arc<List>,
}
impl Default for Real {
    fn default() -> Real {
        Real::new()
    }
}
impl Real {
    pub fn new() -> Real {
        Real::with(std::env::current_exe().unwrap_or_default(), vec![])
    }
    /// With another program than this one, for tests.
    pub fn with(program: PathBuf, env: Vec<(String, String)>) -> Real {
        Real { program, env, list: Arc::default() }
    }
    /// What the last job has done, for tests.
    #[doc(hidden)]
    pub fn deeds(&self) -> Vec<Deed> {
        lock(&self.list.0).back().map(|p| p.deeds.clone()).unwrap_or_default()
    }
    fn start(&self, order: Order, known: Option<String>, owner: isize, told: Told) -> Box<dyn Task> {
        let one = Arc::new(One { state: Mutex::new(State::Going(None)), number: Mutex::default(), line: Mutex::new((None, false)) });
        let (me, program, env, list) = (one.clone(), self.program.clone(), self.env.clone(), self.list.clone());
        // A question may come to the front, since the person has just asked for this.
        // SAFETY: nothing is handed over.
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        let thread = std::thread::Builder::new().name("files at work".into()).spawn(move || {
            let (state, deeds) = me.follow(&program, &env, owner, &order, &told);
            let label = known.unwrap_or_else(|| if let Order::Do(job) = &order { label(job, &deeds) } else { String::new() });
            // First the list, so whoever sees the end can take it back.
            *lock(&me.number) = list.add(label, deeds);
            *lock(&me.state) = state;
            told();
        });
        if let Err(e) = thread {
            *lock(&one.state) = State::Failed(says(&e));
        }
        Box::new(Handle(one))
    }
}
impl Work for Real {
    fn begin(&self, job: Job, owner: isize, told: Told) -> Box<dyn Task> {
        self.start(Order::Do(job), None, owner, told)
    }
    fn last(&self) -> Option<String> {
        lock(&self.list.0).back().map(|p| p.label.clone())
    }
    fn which(&self) -> Option<u64> {
        lock(&self.list.0).back().map(|p| p.number)
    }
    fn undo(&self, which: Option<u64>, owner: isize, told: Told) -> Option<Box<dyn Task>> {
        let past = {
            let mut all = lock(&self.list.0);
            if which.is_some_and(|n| all.back().is_none_or(|p| p.number != n)) {
                return None;
            }
            all.pop_back()?
        };
        Some(self.start(Order::Undo(past.deeds), Some(past.label), owner, told))
    }
}

struct One {
    state: Mutex<State>,
    /// Under which it is on the list, once it is.
    number: Mutex<Option<u64>>,
    /// The input of the process once there is one, and whether it has to stop.
    line: Mutex<(Option<ChildStdin>, bool)>,
}
struct Handle(Arc<One>);
impl Task for Handle {
    fn state(&self) -> State {
        lock(&self.0.state).clone()
    }
    fn which(&self) -> Option<u64> {
        *lock(&self.0.number)
    }
    fn stop(&self) {
        let mut line = lock(&self.0.line);
        line.1 = true;
        if let Some(to) = &mut line.0 {
            // It fails if the job is over.
            let _ = to.write_all(&[STOP]);
        }
    }
}
impl One {
    /// From the start of the process to its end. Also says what can be taken back.
    fn follow(&self, program: &PathBuf, env: &[(String, String)], owner: isize, order: &Order, told: &Told) -> (State, Vec<Deed>) {
        // After an undo that did not get anywhere everything is still to be taken back.
        let before = || if let Order::Undo(d) = order { d.clone() } else { vec![] };
        let failed = |e: std::io::Error| (State::Failed(format!("The work could not be started: {}.", says(&e))), before());
        let mut child = match launch(program, env) {
            Ok(c) => c,
            Err(e) => return failed(e),
        };
        let (Some(mut to), Some(from)) = (child.stdin.take(), child.stdout.take()) else { return failed(ErrorKind::BrokenPipe.into()) };
        // Without its last letter an order is none, so nothing has been done if this fails.
        if let Err(e) = write_order(&mut to, owner, order) {
            return failed(e);
        }
        {
            let mut line = lock(&self.line);
            if line.1 {
                let _ = to.write_all(&[STOP]);
            }
            line.0 = Some(to);
        }
        let (mut from, mut deeds) = (BufReader::new(from), vec![]);
        loop {
            match read_note(&mut from) {
                Ok(Note::Going(n)) => {
                    *lock(&self.state) = State::Going(n);
                    told();
                }
                Ok(Note::Did(d)) => deeds.push(d),
                Ok(Note::End { how, new, says, deeds }) => {
                    let state = match how {
                        How::Done => State::Done(new),
                        How::Stopped => State::Stopped(new),
                        How::Failed => State::Failed(says),
                    };
                    return (state, deeds);
                }
                Err(_) => break,
            }
        }
        // It crashed. A question of it may have locked the window, and nobody else opens that again.
        if owner != 0 {
            // SAFETY: a window that is gone is no harm.
            let _ = unsafe { EnableWindow(HWND(owner as _), true) };
        }
        let deeds = if let Order::Undo(d) = order { d.clone() } else { tidy(deeds, vec![]) };
        (State::Failed("Windows stopped in the middle of it. What was done until then stays.".into()), deeds)
    }
}
fn launch(program: &PathBuf, env: &[(String, String)]) -> std::io::Result<Child> {
    let start = |flags: u32| {
        let mut c = Command::new(program);
        c.arg(WORD).envs(env.iter().cloned()).stdin(Stdio::piped()).stdout(Stdio::piped());
        c.stderr(if cfg!(debug_assertions) { Stdio::inherit() } else { Stdio::null() });
        // Not where we are: that folder could not be renamed for as long as it runs.
        if let Some(f) = program.parent().filter(|f| f.is_dir()) {
            c.current_dir(f);
        }
        c.creation_flags(CREATE_NO_WINDOW.0 | flags).spawn()
    };
    // Core ends everything in its job object together with us.
    match start(CREATE_BREAKAWAY_FROM_JOB.0) {
        // It is not allowed to leave, so it stays inside.
        Err(e) if e.raw_os_error() == Some(ERROR_ACCESS_DENIED.0 as i32) => start(0),
        r => r,
    }
}

#[cfg(test)]
mod tests {
    use super::super::Did;
    use super::*;

    #[test]
    fn work_remembers_the_last_fifty() {
        let list = List::default();
        let deed = |did| Deed::new(did, r"C:\-\nowhere".into(), r"C:\-\nowhere else".into());
        (0..60).for_each(|i| assert!(list.add(i.to_string(), vec![deed(Did::Moved)]).is_some()));
        assert_eq!(list.add("nothing".into(), vec![]), None);
        list.add("only a folder on the way".into(), vec![deed(Did::OnTheWay)]);
        list.add("replaced".into(), vec![Deed { over: true, ..deed(Did::Copied) }]);
        let all = lock(&list.0);
        assert_eq!((all.len(), &all[0].label[..], &all[MOST - 1].label[..]), (MOST, "10", "59"));
    }
    #[test]
    fn work_that_cannot_be_started_says_so() {
        let real = Real::with(r"C:\-\nowhere.exe".into(), vec![]);
        let t = real.begin(Job::Recycle(vec![]), 0, Arc::new(|| {}));
        while matches!(t.state(), State::Going(_)) {
            std::thread::yield_now();
        }
        assert!(matches!(t.state(), State::Failed(_)) && real.last().is_none(), "{:?}", t.state());
    }
}
