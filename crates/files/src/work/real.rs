//! The jobs as the window sees them, and the list of what can be taken back.
use super::deed::{any, label, tidy, Deed};
use super::engine::WORD;
use super::exact::{look, named, says, Mark};
use super::wire::{read_note, write_order, How, Note, Order, STOP};
use super::{Job, State, Tally, Task, Work};
use crate::lock;
use crate::seen::Told;
use std::collections::VecDeque;
use std::io::{BufReader, ErrorKind, Write};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, HWND};
use windows::Win32::System::Threading::{CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};

/// More than anybody takes back.
const MOST: usize = 50;
/// All of them together tell of no more things than this, so that they do not fill the memory. The last one always stays.
const MOST_DEEDS: usize = 50_000;

/// Each thing that can be taken back has another number.
static NEXT: AtomicU64 = AtomicU64::new(1);

struct Past {
    number: u64,
    label: String,
    deeds: Vec<Deed>,
}
#[derive(Default)]
struct List {
    all: Mutex<VecDeque<Past>>,
    /// The one that is being taken back now.
    busy: Mutex<Option<u64>>,
}
impl List {
    fn add(&self, label: String, deeds: Vec<Deed>) -> Option<u64> {
        any(&deeds).then(|| {
            let mut all = lock(&self.all);
            let number = NEXT.fetch_add(1, SeqCst);
            all.push_back(Past { number, label, deeds });
            while all.len() > MOST || (all.len() > 1 && all.iter().map(|p| p.deeds.len()).sum::<usize>() > MOST_DEEDS) {
                all.pop_front();
            }
            number
        })
    }
    /// What can be taken back now.
    fn last<T>(&self, f: impl FnOnce(&Past) -> T) -> Option<T> {
        let busy = lock(&self.busy);
        lock(&self.all).back().filter(|_| busy.is_none()).map(f)
    }
    fn begin(&self, which: Option<u64>) -> Option<(u64, Vec<Deed>)> {
        let mut busy = lock(&self.busy);
        let (number, deeds) = lock(&self.all).back().filter(|p| busy.is_none() && which.is_none_or(|n| n == p.number)).map(|p| (p.number, p.deeds.clone()))?;
        *busy = Some(number);
        Some((number, deeds))
    }
    /// The one that was being taken back is as far as this. What is left of it stays where it was.
    fn left(&self, number: u64, deeds: Vec<Deed>) -> Option<u64> {
        let mut busy = lock(&self.busy);
        *busy = None;
        let mut all = lock(&self.all);
        let i = all.iter().position(|p| p.number == number)?;
        if any(&deeds) {
            all[i].deeds = deeds;
            return Some(number);
        }
        all.remove(i);
        None
    }
}
/// What the window asks about, and what each of them was then. Looked at by a thread of its own, since a server may take its time.
type Asked = Mutex<Option<(Vec<PathBuf>, JoinHandle<Vec<Option<Mark>>>)>>;
/// Jobs done by processes of their own.
pub struct Real {
    program: PathBuf,
    env: Vec<(String, String)>,
    list: Arc<List>,
    asked: Asked,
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
        Real { program, env, list: Arc::default(), asked: Mutex::default() }
    }
    /// What the last job has done, for tests.
    #[doc(hidden)]
    pub fn deeds(&self) -> Vec<Deed> {
        lock(&self.list.all).back().map(|p| p.deeds.clone()).unwrap_or_default()
    }
    fn start(&self, order: Order, back: Option<u64>, owner: isize, told: Told) -> Box<dyn Task> {
        let one = Arc::new(One::default());
        let (me, program, env, list) = (one.clone(), self.program.clone(), self.env.clone(), self.list.clone());
        let was = if let Order::Do(Job::Erase(what)) = &order { lock(&self.asked).take().filter(|a| a.0 == *what) } else { None };
        // A question may come to the front, since the person has just asked for this.
        // SAFETY: nothing is handed over.
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        let thread = std::thread::Builder::new().name("files at work".into()).spawn(move || {
            let (state, deeds, tally) = match was.and_then(other) {
                Some(p) => (State::Failed(format!("{} is another one by now, so nothing was done with it.", named(&p))), vec![], None),
                None => me.follow(&program, &env, owner, &order, &told),
            };
            // First the list, so whoever sees the end can take it back.
            let number = match (back, &order) {
                (Some(n), _) => list.left(n, deeds),
                (None, Order::Do(job)) => list.add(label(job, &deeds), deeds),
                (None, Order::Undo(_)) => None,
            };
            (*lock(&me.number), *lock(&me.tally)) = (number, tally);
            me.over(state);
            told();
        });
        if let Err(e) = thread {
            if let Some(n) = back {
                *lock(&self.list.busy) = None;
                *lock(&one.number) = Some(n);
            }
            one.over(State::Failed(says(&e)));
        }
        Box::new(Handle(one))
    }
}
/// The first that is not what the person was asked about.
fn other((what, was): (Vec<PathBuf>, JoinHandle<Vec<Option<Mark>>>)) -> Option<PathBuf> {
    let was = was.join().ok()?;
    what.into_iter().zip(was).find(|(p, was)| look(p).ok().flatten().is_some_and(|now| !was.is_some_and(|w| w.is(&now)))).map(|f| f.0)
}
impl Work for Real {
    fn begin(&self, job: Job, owner: isize, told: Told) -> Box<dyn Task> {
        self.start(Order::Do(job), None, owner, told)
    }
    fn remember(&self, what: &[PathBuf]) {
        let all = what.to_vec();
        let look = std::thread::Builder::new().spawn(move || all.iter().map(|p| look(p).ok().flatten()).collect());
        *lock(&self.asked) = look.ok().map(|l| (what.to_vec(), l));
    }
    fn last(&self) -> Option<String> {
        self.list.last(|p| p.label.clone())
    }
    fn which(&self) -> Option<u64> {
        self.list.last(|p| p.number)
    }
    fn undo(&self, which: Option<u64>, owner: isize, told: Told) -> Option<Box<dyn Task>> {
        let (number, deeds) = self.list.begin(which)?;
        Some(self.start(Order::Undo(deeds), Some(number), owner, told))
    }
}

struct One {
    state: Mutex<State>,
    tally: Mutex<Option<Tally>>,
    /// Whether it is over, and who else has to know.
    end: Mutex<(bool, Vec<Arc<AtomicBool>>)>,
    /// Under which it is on the list, once it is.
    number: Mutex<Option<u64>>,
    /// The input of the process once there is one, and whether it has to stop.
    line: Mutex<(Option<ChildStdin>, bool)>,
}
impl Default for One {
    fn default() -> One {
        One { state: Mutex::new(State::Going(None)), tally: Mutex::default(), end: Mutex::default(), number: Mutex::default(), line: Mutex::default() }
    }
}
struct Handle(Arc<One>);
impl Task for Handle {
    fn state(&self) -> State {
        lock(&self.0.state).clone()
    }
    fn which(&self) -> Option<u64> {
        *lock(&self.0.number)
    }
    fn tally(&self) -> Option<Tally> {
        *lock(&self.0.tally)
    }
    fn at_end(&self, flag: Arc<AtomicBool>) {
        let mut end = lock(&self.0.end);
        if end.0 {
            flag.store(true, SeqCst);
        } else {
            end.1.push(flag);
        }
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
    fn over(&self, state: State) {
        *lock(&self.state) = state;
        let mut end = lock(&self.end);
        end.0 = true;
        end.1.drain(..).for_each(|f| f.store(true, SeqCst));
    }
    /// From the start of the process to its end. Also says what can be taken back.
    fn follow(&self, program: &PathBuf, env: &[(String, String)], owner: isize, order: &Order, told: &Told) -> (State, Vec<Deed>, Option<Tally>) {
        // After an undo that did not get anywhere everything is still to be taken back.
        let before = || if let Order::Undo(d) = order { d.clone() } else { vec![] };
        let failed = |e: std::io::Error| (State::Failed(format!("The work could not be started: {}.", says(&e))), before(), None);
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
                Ok(Note::End { how, new, says, deeds, tally }) => {
                    let state = match how {
                        How::Done => State::Done(new),
                        How::Stopped => State::Stopped(new),
                        How::Failed => State::Failed(says),
                    };
                    return (state, deeds, Some(tally));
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
        (State::Failed("Windows stopped in the middle of it. What was done until then stays.".into()), deeds, None)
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
        let all = lock(&list.all);
        assert_eq!((all.len(), &all[0].label[..], &all[MOST - 1].label[..]), (MOST, "10", "59"));
    }
    #[test]
    fn work_remembers_no_more_than_fits() {
        let list = List::default();
        let many = |n: usize| vec![Deed { did: Did::Moved, from: "a".into(), to: "b".into(), mark: Mark::default(), over: false, inside: None }; n];
        (0..4).for_each(|i| assert!(list.add(i.to_string(), many(MOST_DEEDS / 3)).is_some()));
        assert_eq!(lock(&list.all).iter().map(|p| &p.label[..]).collect::<Vec<_>>(), ["1", "2", "3"]);
        list.add("large".into(), many(MOST_DEEDS + 1));
        assert_eq!(lock(&list.all).iter().map(|p| &p.label[..]).collect::<Vec<_>>(), ["large"], "the last one stays, however large");
    }
    #[test]
    fn work_keeps_the_place_of_what_is_left() {
        let list = List::default();
        let deed = Deed { did: Did::Moved, from: "a".into(), to: "b".into(), mark: Mark::default(), over: false, inside: None };
        let first = list.add("first".into(), vec![deed.clone(); 2]).unwrap();
        assert_eq!(list.begin(Some(first + 1)), None, "another one");
        assert_eq!(list.begin(Some(first)).map(|b| b.1.len()), Some(2));
        assert_eq!((list.last(|p| p.number), list.begin(None)), (None, None), "one after the other");
        let second = list.add("second".into(), vec![deed.clone()]).unwrap();
        assert_eq!(list.left(first, vec![deed]), Some(first));
        assert_eq!(list.last(|p| p.number), Some(second));
        list.begin(None).unwrap();
        assert_eq!(list.left(second, vec![]), None);
        assert_eq!(list.last(|p| (p.number, p.deeds.len())), Some((first, 1)));
    }
    #[test]
    fn work_that_cannot_be_started_says_so() {
        let real = Real::with(r"C:\-\nowhere.exe".into(), vec![]);
        let t = real.begin(Job::Recycle(vec![]), 0, Arc::new(|| {}));
        while matches!(t.state(), State::Going(_)) {
            std::thread::yield_now();
        }
        assert!(matches!(t.state(), State::Failed(_)) && real.last().is_none(), "{:?}", t.state());
        let flag = Arc::new(AtomicBool::new(false));
        while !flag.load(SeqCst) {
            t.at_end(flag.clone());
        }
    }
}
