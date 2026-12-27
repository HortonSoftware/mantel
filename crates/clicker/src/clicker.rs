//! One run at a time, from the seconds before it to its end. Whoever wants to stop it, wherever they are, says so here.
use crate::body::Body;
use crate::brake::{Brake, Why};
use crate::engine::{self, Chance};
use crate::lock;
use crate::plan::Plan;
use crate::watch::StopKey;
use mantel_capture::store::now;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Still,
    /// Until then the pointer can be brought to its place.
    Counting(u64),
    Running {
        since: u64,
        /// About when it will be done, if it ends by itself.
        until: Option<u64>,
    },
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Face {
    pub phase: Phase,
    /// Why it stopped, if that may be a surprise.
    pub why: Option<Why>,
}
impl Face {
    pub fn on(&self) -> bool {
        self.phase != Phase::Still
    }
}

/// What a run needs to know besides the plan.
#[derive(Clone, Copy, Debug)]
pub struct Start {
    pub after: Duration,
    pub key: StopKey,
}

type Tell = Box<dyn Fn(Face) + Send + Sync>;
struct Inner {
    body: Box<dyn Body>,
    tell: Tell,
    state: Mutex<State>,
    still: Condvar,
}
#[derive(Default)]
struct State {
    going: Option<Arc<Brake>>,
    face: Face,
    /// When it last stopped by something else than its shortcut.
    surprise: Option<Instant>,
    /// The program ends, and nothing starts any more.
    shut: bool,
}

#[derive(Clone)]
pub struct Clicker(Arc<Inner>);

impl Clicker {
    /// `tell` is called from the thread of the run.
    pub fn new(body: Box<dyn Body>, tell: Tell) -> Clicker {
        Clicker(Arc::new(Inner { body, tell, state: Mutex::default(), still: Condvar::new() }))
    }
    pub fn face(&self) -> Face {
        lock(&self.0.state).face
    }

    pub fn start(&self, plan: Plan, how: Start) -> Result<(), String> {
        let plan = plan.fit();
        let brake = Brake::new().map_err(|e| e.message())?;
        {
            let mut s = lock(&self.0.state);
            if s.shut {
                return Err("The clicker is ending.".into());
            }
            if s.going.is_some() {
                return Err("It is running already.".into());
            }
            s.going = Some(brake.clone());
        }
        // From here on it is over when this is dropped, whatever happens.
        let over = Over(self.0.clone(), brake.clone());
        let body = &self.0.body;
        body.ready(&plan)?;
        // The way out comes first. Without it nothing starts.
        let watch = body.watch(&brake, how.key, plan.mouse_stops)?;
        let minder = body.minder(plan.button)?;
        self.face_is(Face { phase: Phase::Counting(now() + how.after.as_millis() as u64), why: None });
        std::thread::Builder::new()
            .name("clicker".into())
            .spawn(move || {
                let inner = over.0.clone();
                let mut stuck = false;
                let why = match before(&inner, &brake, how.after) {
                    Some(why) => why,
                    None => match inner.body.world(brake.clone()) {
                        Ok(mut world) => {
                            // It sleeps nearly all of the time, so this takes nothing from others.
                            // SAFETY: only this thread.
                            let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
                            brake.go_live();
                            let since = now();
                            over.face_is(Face { phase: Phase::Running { since, until: plan.lasts().map(|l| since + l.as_millis() as u64) }, why: None });
                            let ended = engine::run(&plan, &mut *inner.body.hand(), &mut *world, &mut Chance::new(since));
                            stuck = ended.stuck;
                            ended.why
                        }
                        Err(_) => Why::Refused,
                    },
                };
                brake.pull(why);
                drop(watch);
                // If the button could not be let go, the helper goes on trying: it hears nothing and takes us for dead.
                if !stuck {
                    minder.all_is_well();
                }
                drop(over);
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// False if it does not run.
    pub fn stop(&self, why: Why) -> bool {
        let s = lock(&self.0.state);
        s.going.iter().for_each(|b| b.pull(why));
        s.going.is_some()
    }
    /// The shortcut. If it was to stop a run that has just ended by itself, or if it is the stop key as well, it must not start a new one.
    pub fn toggle(&self, plan: Plan, how: Start) -> Result<(), String> {
        const JUST: Duration = Duration::from_millis(700);
        if self.stop(Why::Asked) || lock(&self.0.state).surprise.is_some_and(|t| t.elapsed() < JUST) {
            return Ok(());
        }
        self.start(plan, how)
    }
    /// Stops for good, and returns once the button is let go.
    pub fn end(&self) {
        let mut s = lock(&self.0.state);
        s.shut = true;
        s.going.iter().for_each(|b| b.pull(Why::Ending));
        drop(self.0.still.wait_timeout_while(s, Duration::from_secs(2), |s| s.going.is_some()));
    }
    fn face_is(&self, f: Face) {
        self.0.face_is(f)
    }
}
impl Inner {
    fn face_is(&self, f: Face) {
        lock(&self.state).face = f;
        (self.tell)(f);
    }
}

/// The seconds before, and until the keys of the shortcut are up.
fn before(inner: &Inner, brake: &Brake, after: Duration) -> Option<Why> {
    if let Some(w) = brake.wait(after) {
        return Some(w);
    }
    // Only for a moment after a shortcut. Whoever holds them longer means it.
    for _ in 0..50 {
        if !inner.body.keys_down() {
            break;
        }
        if let Some(w) = brake.wait(Duration::from_millis(20)) {
            return Some(w);
        }
    }
    brake.pulled()
}

/// However a run ends, also by a panic, this says that it has.
struct Over(Arc<Inner>, Arc<Brake>);
impl Over {
    fn face_is(&self, f: Face) {
        self.0.face_is(f)
    }
}
impl Drop for Over {
    fn drop(&mut self) {
        let why = self.1.pulled();
        let face = Face { phase: Phase::Still, why: why.filter(|w| w.text().is_some()) };
        {
            // Both at once: the next run may begin right after this, and must not be taken for still.
            let mut s = lock(&self.0.state);
            (s.going, s.face) = (None, face);
            s.surprise = why.filter(|w| *w != Why::Asked).map(|_| Instant::now());
        }
        (self.0.tell)(face);
        self.0.still.notify_all();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::body::{Dry, Kept, Minder};
    use crate::engine::{Hand, World};
    use crate::plan::{Button, End, Kind};
    use std::sync::mpsc::{channel, Receiver, Sender};

    /// The output writes down what comes, with the real time.
    #[derive(Clone, Default)]
    pub struct Log(pub Arc<Mutex<Vec<(Instant, &'static str)>>>);
    impl Log {
        fn put(&self, s: &'static str) -> bool {
            lock(&self.0).push((Instant::now(), s));
            true
        }
        pub fn all(&self, what: &str) -> Vec<Instant> {
            lock(&self.0).iter().filter(|l| l.1 == what).map(|l| l.0).collect()
        }
        pub fn last(&self) -> Option<&'static str> {
            lock(&self.0).last().map(|l| l.1)
        }
    }
    impl Hand for Log {
        fn go(&mut self, _: i32, _: i32) -> bool {
            true
        }
        fn press(&mut self, _: Button) -> bool {
            self.put("down")
        }
        fn release(&mut self, _: Button) -> bool {
            self.put("up")
        }
    }
    impl Minder for Log {
        fn all_is_well(self: Box<Self>) {
            self.put("well");
        }
    }
    /// The real time and the real brake, but nothing of the computer.
    pub struct Paper {
        pub log: Log,
        pub no_watch: bool,
    }
    impl Body for Paper {
        fn ready(&self, p: &Plan) -> Result<(), String> {
            Dry.ready(p)
        }
        fn watch(&self, _: &Arc<Brake>, _: StopKey, _: bool) -> Result<Kept, String> {
            if self.no_watch {
                Err("No way out.".into())
            } else {
                Ok(Box::new(()))
            }
        }
        fn minder(&self, _: Button) -> Result<Box<dyn Minder>, String> {
            Ok(Box::new(self.log.clone()))
        }
        fn keys_down(&self) -> bool {
            false
        }
        fn hand(&self) -> Box<dyn Hand> {
            Box::new(self.log.clone())
        }
        fn world(&self, b: Arc<Brake>) -> Result<Box<dyn World>, String> {
            Dry.world(b)
        }
    }
    pub fn paper(no_watch: bool) -> (Clicker, Log, Receiver<Face>) {
        let (log, (tell, told)) = (Log::default(), channel());
        let tell: Mutex<Sender<Face>> = Mutex::new(tell);
        let c = Clicker::new(
            Box::new(Paper { log: log.clone(), no_watch }),
            Box::new(move |f| {
                let _ = lock(&tell).send(f);
            }),
        );
        (c, log, told)
    }
    const LONG: Duration = Duration::from_secs(20);
    const NOW: Start = Start { after: Duration::ZERO, key: StopKey::Esc };
    fn until(told: &Receiver<Face>, f: impl Fn(&Face) -> bool) -> Face {
        loop {
            let face = told.recv_timeout(LONG).expect("it goes on");
            if f(&face) {
                return face;
            }
        }
    }
    fn running(f: &Face) -> bool {
        matches!(f.phase, Phase::Running { .. })
    }

    #[test]
    fn each_way_of_stopping_ends_a_held_button_at_once() {
        for why in [Why::Asked, Why::Key, Why::Corner, Why::Mouse, Why::Session, Why::Bar, Why::Ending] {
            let (c, log, told) = paper(false);
            // Held for an hour, so only the stop can have let it go.
            c.start(Plan { kind: Kind::Hold, rate: 1.0, per: crate::plan::Per::Hour, ..Plan::default() }, NOW).unwrap();
            until(&told, running);
            while log.last() != Some("down") {
                std::thread::yield_now();
            }
            let at = Instant::now();
            assert!(c.stop(why));
            let f = until(&told, |f| !f.on());
            assert!(at.elapsed() < Duration::from_secs(5), "{why:?}");
            assert_eq!(f.why, why.text().map(|_| why));
            let did: Vec<_> = lock(&log.0).iter().map(|l| l.1).collect();
            assert_eq!(did, ["down", "up", "well"], "{why:?}");
            assert!(!c.stop(why), "there is nothing left to stop");
        }
    }
    #[test]
    fn nothing_is_clicked_if_it_is_stopped_in_the_seconds_before() {
        let (c, log, told) = paper(false);
        c.start(Plan::default(), Start { after: LONG, ..NOW }).unwrap();
        assert!(matches!(until(&told, Face::on).phase, Phase::Counting(_)));
        assert_eq!(c.start(Plan::default(), NOW), Err("It is running already.".into()));
        c.stop(Why::Key);
        until(&told, |f| !f.on());
        assert!(log.all("down").is_empty());
    }
    #[test]
    fn without_a_way_out_nothing_starts() {
        let (c, log, _told) = paper(true);
        assert_eq!(c.start(Plan::default(), NOW), Err("No way out.".into()));
        assert!(!c.face().on() && lock(&log.0).is_empty());
        assert!(!c.stop(Why::Asked), "and it can be tried again");
        assert!(c.start(Plan { at: crate::plan::At::Places, ..Plan::default() }, NOW).is_err(), "no place was chosen");
    }
    #[test]
    fn the_shortcut_that_comes_with_the_stop_key_starts_nothing_new() {
        let (c, _, told) = paper(false);
        c.toggle(Plan::default(), NOW).unwrap();
        until(&told, running);
        c.stop(Why::Key);
        until(&told, |f| !f.on());
        c.toggle(Plan::default(), NOW).unwrap();
        assert!(!c.face().on());
        std::thread::sleep(Duration::from_millis(750));
        c.toggle(Plan::default(), NOW).unwrap();
        until(&told, running);
        c.toggle(Plan::default(), NOW).unwrap();
        until(&told, |f| !f.on());
        // Stopped with the shortcut, so it may start again at once.
        c.toggle(Plan::default(), NOW).unwrap();
        until(&told, running);
        c.end();
        assert!(!c.face().on() && c.start(Plan::default(), NOW).is_err(), "it has ended for good");
    }
    #[test]
    fn a_new_run_is_not_taken_for_still_when_the_last_one_ends() {
        let (c, _, _told) = paper(false);
        for _ in 0..200 {
            while c.start(Plan::default(), NOW).is_err() {
                std::thread::yield_now();
            }
            // Until it is stopped, whatever is left of the one before must not show.
            assert!((0..20).all(|_| c.face().on()));
            c.stop(Why::Asked);
        }
    }
    /// The real timer and a made-up output. A PC that is busy is late now and then, so this asks for what most clicks are like; the
    /// example `clicker-measure` says more.
    #[test]
    fn high_rates_are_even_and_never_passed() {
        for rate in [50.0, 500.0] {
            let (c, log, told) = paper(false);
            c.start(Plan { rate, end: End::Seconds(2), ..Plan::default() }, NOW).unwrap();
            until(&told, |f| !f.on());
            let (down, up) = (log.all("down"), log.all("up"));
            assert!(down.len() as f64 <= rate * 2.0 + 1.0, "{} at {rate} a second", down.len());
            assert_eq!(up.len(), down.len());
            let mut gaps: Vec<f64> = down.windows(2).map(|w| (w[1] - w[0]).as_secs_f64() * rate).collect();
            gaps.sort_by(f64::total_cmp);
            let middle = gaps[gaps.len() / 2];
            assert!((0.7..1.6).contains(&middle), "{middle} of the time between two at {rate} a second");
        }
    }
}
