//! The run itself: when each click comes, and that no button stays down, however it ends. It knows neither Windows nor the real time.
use crate::brake::Why;
use crate::plan::{At, Button, Plan};
use std::time::Duration;

/// The output. The real one is in [`crate::body`]; no test ever has it.
pub trait Hand {
    /// Puts the pointer there. False if it is not there afterwards.
    fn go(&mut self, x: i32, y: i32) -> bool;
    /// False if Windows did not take it.
    fn press(&mut self, b: Button) -> bool;
    fn release(&mut self, b: Button) -> bool;
}

/// The time, and all that can end a run.
pub trait World {
    /// Since some beginning.
    fn now(&self) -> Duration;
    /// Until then, or until something ends it. That is told also if the time has passed already.
    fn wait(&mut self, until: Duration) -> Option<Why>;
    /// Just before a click: whether there is anything against it.
    fn look(&mut self) -> Option<Why>;
    /// Until when the person has the pointer, if they are moving it now. Always later than now.
    fn theirs(&self) -> Option<Duration>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ended {
    pub why: Why,
    pub clicks: u64,
    /// The button could not be let go. Whoever hears this has to see to it.
    pub stuck: bool,
}

/// Knows whether the button is down, and lets go when it is dropped, also in a panic.
struct Finger<'a> {
    hand: &'a mut dyn Hand,
    button: Button,
    down: bool,
}
impl Finger<'_> {
    fn press(&mut self) -> bool {
        // Before it is done, not after: too much is let go rather than too little.
        self.down = true;
        let taken = self.hand.press(self.button);
        self.down = taken;
        taken
    }
    fn release(&mut self) -> bool {
        if self.down {
            self.down = !self.hand.release(self.button);
        }
        !self.down
    }
}
impl Drop for Finger<'_> {
    fn drop(&mut self) {
        self.release();
    }
}

/// Good enough for a pause that is a little longer or shorter.
pub struct Chance(u64);
impl Chance {
    pub fn new(seed: u64) -> Chance {
        Chance(seed | 1)
    }
    /// Between -1 and 1.
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    }
}

pub fn run(plan: &Plan, hand: &mut dyn Hand, world: &mut dyn World, chance: &mut Chance) -> Ended {
    let plan = plan.clone().fit();
    let mut finger = Finger { hand, button: plan.button, down: false };
    let mut clicks = 0;
    let why = clicking(&plan, &mut finger, world, chance, &mut clicks);
    let stuck = !finger.release();
    Ended { why, clicks, stuck }
}

fn clicking(plan: &Plan, finger: &mut Finger, world: &mut dyn World, chance: &mut Chance, clicks: &mut u64) -> Why {
    let every = plan.every();
    let limit = world.now() + plan.time();
    let over = |own: bool| if own { Why::Done } else { Why::Most };
    let mut due = world.now();
    loop {
        let mut next = due;
        loop {
            if let Some(why) = world.wait(next.min(limit)) {
                return why;
            }
            if world.now() >= limit {
                return over(matches!(plan.end, crate::plan::End::Seconds(_)));
            }
            // At places each click puts the pointer back. Without this pause nobody would get as far as a corner or a Stop button.
            match world.theirs() {
                Some(t) if plan.at == At::Places => next = t,
                _ => break,
            }
        }
        if let Some(why) = world.look() {
            return why;
        }
        if plan.at == At::Places {
            // There always is one, or it would not have started.
            let Some((x, y)) = plan.places.get(*clicks as usize % plan.places.len().max(1)) else { return Why::Place };
            if !finger.hand.go(*x, *y) {
                return Why::Place;
            }
        }
        let step = every.mul_f64(1.0 + chance.next() * plan.spread as f64 / 100.0);
        let at = world.now();
        for (down, up) in plan.beat(step).presses() {
            if let Some(why) = world.wait(at + *down) {
                return why;
            }
            if !finger.press() {
                return Why::Refused;
            }
            let why = world.wait((at + *up).min(limit));
            if !finger.release() {
                return why.unwrap_or(Why::Refused);
            }
            if let Some(why) = why {
                return why;
            }
        }
        *clicks += 1;
        if *clicks >= plan.clicks() {
            return over(matches!(plan.end, crate::plan::End::Clicks(_)));
        }
        // By the clock and not by the last click, so that being late once does not make all later ones late. What was missed for
        // longer than a click is not made up for, and two are never closer than half the time between them.
        let from = if at > due + step { at } else { due };
        due = (from + step).max(at + step / 2);
    }
}

/// A made-up computer: the output writes down what it was told, and the time only passes when somebody waits.
#[cfg(test)]
pub(crate) mod made_up {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum Did {
        Go(i32, i32),
        Down(Button),
        Up(Button),
    }
    #[derive(Default)]
    pub struct State {
        pub now: Duration,
        pub did: Vec<(Duration, Did)>,
        /// When what ends it.
        pub ends: Option<(Duration, Why)>,
        pub looks: Option<(Duration, Why)>,
        /// The person moves the mouse from then until then.
        pub theirs: Option<(Duration, Duration)>,
        pub no_press: bool,
        pub no_release: bool,
        pub no_go: bool,
        pub late: Option<(Duration, Duration)>,
        pub panics: bool,
    }
    #[derive(Clone, Default)]
    pub struct Computer(pub Rc<RefCell<State>>);
    impl Computer {
        fn put(&self, d: Did) {
            let mut s = self.0.borrow_mut();
            let now = s.now;
            s.did.push((now, d));
        }
        pub fn presses(&self) -> Vec<Duration> {
            self.0.borrow().did.iter().filter(|d| matches!(d.1, Did::Down(_))).map(|d| d.0).collect()
        }
        /// Every press was let go before the next one, and none is left.
        pub fn free(&self) -> bool {
            let mut down = false;
            for (_, d) in &self.0.borrow().did {
                match d {
                    Did::Down(_) if down => return false,
                    Did::Up(_) if !down => return false,
                    Did::Down(_) => down = true,
                    Did::Up(_) => down = false,
                    _ => {}
                }
            }
            !down
        }
    }
    impl Hand for Computer {
        fn go(&mut self, x: i32, y: i32) -> bool {
            self.put(Did::Go(x, y));
            !self.0.borrow().no_go
        }
        fn press(&mut self, b: Button) -> bool {
            if self.0.borrow().no_press {
                return false;
            }
            self.put(Did::Down(b));
            true
        }
        fn release(&mut self, b: Button) -> bool {
            if self.0.borrow().no_release {
                return false;
            }
            self.put(Did::Up(b));
            true
        }
    }
    impl World for Computer {
        fn now(&self) -> Duration {
            self.0.borrow().now
        }
        fn wait(&mut self, until: Duration) -> Option<Why> {
            let mut s = self.0.borrow_mut();
            if s.panics && s.did.len() == 3 {
                drop(s);
                panic!("made up");
            }
            let to = until.max(s.now);
            if let Some((at, why)) = s.ends.filter(|e| e.0 <= to) {
                s.now = s.now.max(at);
                return Some(why);
            }
            s.now = to;
            if let Some((_, by)) = s.late.take_if(|l| l.0 <= to) {
                s.now += by;
            }
            None
        }
        fn look(&mut self) -> Option<Why> {
            let s = self.0.borrow();
            s.looks.filter(|l| l.0 <= s.now).map(|l| l.1)
        }
        fn theirs(&self) -> Option<Duration> {
            let s = self.0.borrow();
            s.theirs.filter(|t| t.0 <= s.now && s.now < t.1).map(|t| t.1)
        }
    }
    pub fn go(plan: &Plan, set: impl FnOnce(&mut State)) -> (Computer, Ended) {
        let c = Computer::default();
        set(&mut c.0.borrow_mut());
        let e = run(plan, &mut c.clone(), &mut c.clone(), &mut Chance::new(7));
        (c, e)
    }
}

#[cfg(test)]
mod tests {
    use super::made_up::*;
    use super::*;
    use crate::plan::{End, Kind, Per, MOST_CLICKS, MOST_TIME};

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }
    fn plan(rate: f64, end: End) -> Plan {
        Plan { rate, end, ..Plan::default() }
    }

    #[test]
    fn clicks_come_evenly_and_end_with_their_number() {
        let (c, e) = go(&plan(20.0, End::Clicks(5)), |_| {});
        assert_eq!(e, Ended { why: Why::Done, clicks: 5, stuck: false });
        assert_eq!(c.presses(), [0, 50, 100, 150, 200].map(ms));
        assert!(c.free());
        let (c, e) = go(&plan(20.0, End::Seconds(2)), |_| {});
        assert_eq!((e.why, e.clicks, c.presses().len()), (Why::Done, 40, 40));
        // Two presses for each, all of them apart.
        let (c, e) = go(&Plan { kind: Kind::Double, button: Button::Right, ..plan(2.0, End::Clicks(2)) }, |_| {});
        assert_eq!((e.clicks, c.presses()), (2, [0, 60, 500, 560].map(ms).to_vec()));
        assert!(c.free() && c.0.borrow().did.iter().all(|d| matches!(d.1, Did::Down(Button::Right) | Did::Up(Button::Right))));
        // Held for the whole time but for a short pause.
        let (c, _) = go(&Plan { kind: Kind::Hold, per: Per::Minute, ..plan(30.0, End::Clicks(2)) }, |_| {});
        let up: Vec<_> = c.0.borrow().did.iter().filter(|d| matches!(d.1, Did::Up(_))).map(|d| d.0).collect();
        assert_eq!((c.presses(), up), ([0, 2000].map(ms).to_vec(), [1950, 3950].map(ms).to_vec()));
    }
    #[test]
    fn being_late_is_not_made_up_for_with_a_burst() {
        let (c, _) = go(&plan(100.0, End::Clicks(200)), |s| s.late = Some((ms(500), ms(700))));
        let p = c.presses();
        let gaps: Vec<_> = p.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(gaps.iter().all(|g| *g >= ms(5)), "{gaps:?}");
        assert_eq!(gaps.iter().filter(|g| **g != ms(10)).count(), 1, "only the one that was late");
        // A little late: the next one is in time again.
        let (c, _) = go(&plan(100.0, End::Clicks(200)), |s| s.late = Some((ms(500), ms(3))));
        assert_eq!(c.presses().last(), Some(&ms(1990)));
    }
    #[test]
    fn a_spread_keeps_the_rate() {
        let (c, _) = go(&Plan { spread: 20, ..plan(100.0, End::Clicks(5000)) }, |_| {});
        let p = c.presses();
        let gaps: Vec<_> = p.windows(2).map(|w| (w[1] - w[0]).as_secs_f64() * 1000.0).collect();
        assert!(gaps.iter().all(|g| *g > 7.99 && *g < 12.01));
        assert!(gaps.iter().any(|g| *g < 8.5) && gaps.iter().any(|g| *g > 11.5));
        let mean = gaps.iter().sum::<f64>() / gaps.len() as f64;
        assert!((mean - 10.0).abs() < 0.1, "{mean}");
    }
    #[test]
    fn places_are_taken_in_turn() {
        let places = vec![(10, 20), (30, 40), (-50, 60)];
        let p = Plan { at: At::Places, places: places.clone(), ..plan(10.0, End::Clicks(7)) };
        let (c, _) = go(&p, |_| {});
        let went: Vec<_> = c.0.borrow().did.iter().filter_map(|d| if let Did::Go(x, y) = d.1 { Some((x, y)) } else { None }).collect();
        assert_eq!(went, [0, 1, 2, 0, 1, 2, 0].map(|i| places[i]));
        let (c, e) = go(&p, |s| s.no_go = true);
        assert_eq!((e.why, c.presses().len()), (Why::Place, 0), "it never clicks somewhere else");
        let (c, e) = go(&Plan { places: vec![], ..p }, |_| {});
        assert_eq!((e.why, c.presses().len()), (Why::Place, 0));
    }
    #[test]
    fn the_pointer_is_not_pulled_out_of_a_hand() {
        let p = Plan { at: At::Places, places: vec![(10, 20)], mouse_stops: false, ..plan(500.0, End::Never) };
        let hand = Some((ms(100), ms(1500)));
        let (c, e) = go(&p, |s| (s.theirs, s.ends) = (hand, Some((ms(2000), Why::Asked))));
        let within = |d: &&(Duration, Did)| matches!(d.1, Did::Go(..)) && d.0 >= ms(100) && d.0 < ms(1500);
        assert_eq!(c.0.borrow().did.iter().filter(within).count(), 0);
        assert!(e.clicks > 250 && e.clicks <= 301, "it goes on after that, without a burst: {}", e.clicks);
        // So the corner is reached, and it ends there.
        let (c, e) = go(&p, |s| (s.theirs, s.ends) = (hand, Some((ms(400), Why::Corner))));
        assert_eq!((e.why, c.0.borrow().now, c.free()), (Why::Corner, ms(400), true));
        // The time that was set ends it all the same, and at the pointer nothing is pulled.
        let (c, e) = go(&Plan { end: End::Seconds(1), ..p.clone() }, |s| s.theirs = hand);
        assert_eq!((e.why, c.0.borrow().now), (Why::Done, ms(1000)));
        let (_, e) = go(&Plan { at: At::Pointer, end: End::Seconds(1), ..p }, |s| s.theirs = hand);
        assert_eq!(e.clicks, 500);
    }
    #[test]
    fn no_button_stays_down_whenever_it_is_stopped() {
        for kind in [Kind::Single, Kind::Double, Kind::Hold] {
            for at in (0..400).step_by(7) {
                let (c, e) = go(&Plan { kind, ..plan(5.0, End::Never) }, |s| s.ends = Some((ms(at), Why::Key)));
                assert_eq!((e.why, e.stuck), (Why::Key, false));
                assert!(c.free(), "{kind:?} at {at}");
                assert!(c.0.borrow().did.iter().all(|d| d.0 <= ms(at)), "nothing comes after the stop");
            }
        }
    }
    #[test]
    fn no_button_stays_down_after_a_panic() {
        let c = Computer::default();
        c.0.borrow_mut().panics = true;
        let (mut a, mut b) = (c.clone(), c.clone());
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&plan(10.0, End::Never), &mut a, &mut b, &mut Chance::new(1))));
        assert!(r.is_err() && c.presses().len() == 2 && c.free());
    }
    #[test]
    fn a_button_that_cannot_be_let_go_is_reported() {
        let (_, e) = go(&plan(10.0, End::Never), |s| s.no_release = true);
        assert_eq!((e.why, e.stuck, e.clicks), (Why::Refused, true, 0));
        let (c, e) = go(&plan(10.0, End::Never), |s| s.no_press = true);
        assert_eq!((e.why, e.stuck, c.0.borrow().did.len()), (Why::Refused, false, 0));
    }
    #[test]
    fn a_look_before_each_click_can_stop_it() {
        for why in [Why::Corner, Why::Session, Why::Slept] {
            let (c, e) = go(&plan(10.0, End::Never), |s| s.looks = Some((ms(250), why)));
            assert_eq!((e.why, e.clicks), (why, 3));
            assert!(c.free());
        }
        let (c, e) = go(&plan(10.0, End::Never), |s| s.looks = Some((ms(0), Why::Corner)));
        assert_eq!((e.why, c.presses().len()), (Why::Corner, 0), "also before the first one");
    }
    #[test]
    fn it_ends_at_the_limit_that_is_always_there() {
        let (c, e) = go(&Plan { per: Per::Hour, ..plan(60.0, End::Never) }, |_| {});
        assert_eq!((e.why, e.clicks), (Why::Most, 720));
        assert!(c.0.borrow().now <= MOST_TIME);
        // A plan that was not checked by anybody is checked here.
        let wild = Plan { rate: 1e9, end: End::Clicks(u64::MAX), ..Plan::default() };
        let (c, e) = go(&wild, |s| s.ends = Some((ms(1000), Why::Asked)));
        assert!(e.clicks <= 500 && c.presses().len() <= 501, "{}", e.clicks);
        assert_eq!(wild.clicks(), MOST_CLICKS);
        // The time ends while the button is held.
        let (c, e) = go(&Plan { kind: Kind::Hold, per: Per::Minute, ..plan(1.0, End::Seconds(5)) }, |_| {});
        assert_eq!((e.why, c.0.borrow().now, c.free()), (Why::Done, ms(5000), true));
    }
}
