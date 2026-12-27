//! Which presses of the right button are ours. Explorer goes into a loop of its own as soon as it sees the button go down, and
//! leaves it only with its own menu. So a press over files is held back until it is clear whose it is, and played back in full if it
//! is not ours, or if we take too long: then Explorer never knows that we were there. This is the rule alone, without a mouse.

/// From button up until our menu has to be ready.
pub const PATIENCE: u32 = 600;
/// From ready until it has to be on the screen.
pub const SHOWING: u32 = 500;
/// So long a press is held back at most. By then the button may have gone up without us, so Explorer gets a whole click and never a
/// press alone, which would begin to pull something with no hand on the button.
pub const HOLDING: u32 = 5000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum In {
    /// `ours`: over files, and nothing speaks against it.
    Down {
        at: (i32, i32),
        ours: bool,
    },
    Up,
    Move {
        at: (i32, i32),
    },
    /// Any other button.
    Other,
    /// The key for the menu, with the focus on files.
    Key,
    /// All that the menu needs is here.
    Ready(u64),
    /// Not one of ours.
    No(u64),
    Shown(u64),
    Late,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    /// Find out what is there.
    Ask {
        menu: u64,
        at: (i32, i32),
    },
    AskKey {
        menu: u64,
    },
    Show(u64),
    /// Give the button back, as if we had not been there. Only if nobody has shown the menu.
    Play {
        menu: u64,
        at: (i32, i32),
        up: bool,
    },
    /// The same for the key.
    PlayKey {
        menu: u64,
    },
    Timer(u32),
    NoTimer,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Idle,
    /// The button is down, and only we know.
    Held {
        menu: u64,
        at: (i32, i32),
        ready: bool,
    },
    /// It is up again, and we are not ready.
    Waiting {
        menu: u64,
        at: (i32, i32),
    },
    Showing {
        menu: u64,
        at: Option<(i32, i32)>,
    },
    Keyed {
        menu: u64,
    },
    /// Explorer has it. The button going up is for Explorer, too.
    Passing,
    /// Explorer has had the whole click already, so the button going up is for nobody.
    Given,
}
pub struct Gate {
    state: State,
    last: u64,
    /// So far a hand may shake.
    slack: (i32, i32),
}
impl Default for Gate {
    fn default() -> Self {
        Gate { state: State::Idle, last: 0, slack: (4, 4) }
    }
}
impl Gate {
    pub fn new(slack: (i32, i32)) -> Gate {
        Gate { slack, ..Gate::default() }
    }
    /// Moves of the mouse are of interest.
    pub fn holds(&self) -> bool {
        matches!(self.state, State::Held { .. })
    }
    /// Ours may be on its way to the screen just now.
    pub fn shows(&self) -> bool {
        matches!(self.state, State::Showing { .. })
    }
    /// True keeps it from everybody else.
    pub fn put(&mut self, i: In, does: &mut Vec<Do>) -> bool {
        use State::*;
        match (i, self.state) {
            (In::Down { at, ours }, was) => {
                // Two clicks in a row: the first one is given back, and Explorer gets both.
                match was {
                    // A second press without the first going up only comes from programs.
                    Held { menu, at, .. } | Waiting { menu, at } | Showing { menu, at: Some(at) } => {
                        does.extend([Do::NoTimer, Do::Play { menu, at, up: true }]);
                        self.state = Passing;
                        return false;
                    }
                    Keyed { menu } | Showing { menu, at: None } => {
                        does.extend([Do::NoTimer, Do::PlayKey { menu }]);
                        self.state = Passing;
                        return false;
                    }
                    _ => {}
                }
                if !ours {
                    self.state = Passing;
                    return false;
                }
                self.last += 1;
                self.state = Held { menu: self.last, at, ready: false };
                does.extend([Do::Ask { menu: self.last, at }, Do::Timer(HOLDING)]);
                true
            }
            (In::Up, Held { menu, at, ready }) => {
                if ready {
                    self.state = Showing { menu, at: Some(at) };
                    does.extend([Do::Show(menu), Do::Timer(SHOWING)]);
                } else {
                    self.state = Waiting { menu, at };
                    does.push(Do::Timer(PATIENCE));
                }
                true
            }
            (In::Up, Passing) => {
                self.state = Idle;
                false
            }
            (In::Up, Given) => {
                self.state = Idle;
                true
            }
            // It is being pulled, and what comes of that is up to Explorer.
            (In::Move { at: to }, Held { menu, at, .. }) if (to.0 - at.0).abs() > self.slack.0 || (to.1 - at.1).abs() > self.slack.1 => {
                self.state = Passing;
                does.extend([Do::NoTimer, Do::Play { menu, at, up: false }]);
                false
            }
            (In::Other, Held { menu, at, .. }) => {
                self.state = Passing;
                does.extend([Do::NoTimer, Do::Play { menu, at, up: false }]);
                false
            }
            // It would overtake the right click, and our menu would be for something that is not chosen any more. So Explorer gets both.
            (In::Other, Waiting { menu, at } | Showing { menu, at: Some(at) }) => {
                self.state = Idle;
                does.extend([Do::NoTimer, Do::Play { menu, at, up: true }]);
                false
            }
            (In::Other, Keyed { menu } | Showing { menu, at: None }) => {
                self.state = Idle;
                does.extend([Do::NoTimer, Do::PlayKey { menu }]);
                false
            }
            (In::Key, Idle | Passing | Given) => {
                self.last += 1;
                self.state = Keyed { menu: self.last };
                does.extend([Do::AskKey { menu: self.last }, Do::Timer(PATIENCE)]);
                true
            }
            (In::Ready(m), Held { menu, at, .. }) if m == menu => {
                self.state = Held { menu, at, ready: true };
                false
            }
            (In::Ready(m), Waiting { menu, at }) if m == menu => {
                self.state = Showing { menu, at: Some(at) };
                does.extend([Do::Show(menu), Do::Timer(SHOWING)]);
                false
            }
            (In::Ready(m), Keyed { menu }) if m == menu => {
                self.state = Showing { menu, at: None };
                does.extend([Do::Show(menu), Do::Timer(SHOWING)]);
                false
            }
            (In::No(m), Held { menu, at, .. }) if m == menu => {
                self.state = Passing;
                does.extend([Do::NoTimer, Do::Play { menu, at, up: false }]);
                false
            }
            (In::No(m), Waiting { menu, at } | Showing { menu, at: Some(at) }) if m == menu => {
                self.state = Idle;
                does.extend([Do::NoTimer, Do::Play { menu, at, up: true }]);
                false
            }
            (In::No(m), Keyed { menu } | Showing { menu, at: None }) if m == menu => {
                self.state = Idle;
                does.extend([Do::NoTimer, Do::PlayKey { menu }]);
                false
            }
            (In::Shown(m), Showing { menu, .. }) if m == menu => {
                self.state = Idle;
                does.push(Do::NoTimer);
                false
            }
            (In::Late, Held { menu, at, .. }) => {
                self.state = Given;
                does.push(Do::Play { menu, at, up: true });
                false
            }
            (In::Late, Waiting { menu, at } | Showing { menu, at: Some(at) }) => {
                self.state = Idle;
                does.push(Do::Play { menu, at, up: true });
                false
            }
            (In::Late, Keyed { menu } | Showing { menu, at: None }) => {
                self.state = Idle;
                does.push(Do::PlayKey { menu });
                false
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const P: (i32, i32) = (100, 100);

    /// What is done, and which were kept.
    fn run(all: &[In]) -> (Vec<Do>, Vec<bool>, Gate) {
        let (mut g, mut does) = (Gate::default(), vec![]);
        let kept = all.iter().map(|i| g.put(*i, &mut does)).collect();
        (does, kept, g)
    }
    const DOWN: In = In::Down { at: P, ours: true };
    const PLAY: Do = Do::Play { menu: 1, at: P, up: true };
    const PULL: Do = Do::Play { menu: 1, at: P, up: false };

    #[test]
    fn a_quick_menu_shows_when_the_button_goes_up() {
        let (does, kept, _) = run(&[DOWN, In::Move { at: (102, 99) }, In::Ready(1), In::Up, In::Shown(1), In::Late]);
        assert_eq!(does, [Do::Ask { menu: 1, at: P }, Do::Timer(HOLDING), Do::Show(1), Do::Timer(SHOWING), Do::NoTimer]);
        assert_eq!(kept, [true, false, false, true, false, false]);
        let (does, ..) = run(&[DOWN, In::Up, In::Ready(1), In::Shown(1)]);
        assert_eq!(does, [Do::Ask { menu: 1, at: P }, Do::Timer(HOLDING), Do::Timer(PATIENCE), Do::Show(1), Do::Timer(SHOWING), Do::NoTimer]);
    }
    #[test]
    fn whatever_goes_wrong_explorer_gets_the_click() {
        // Every way that ends without our menu on the screen.
        for (ways, played) in [
            (&[DOWN, In::Up, In::Late][..], PLAY),
            (&[DOWN, In::Up, In::No(1)], PLAY),
            (&[DOWN, In::Up, In::Ready(1), In::Late], PLAY),
            (&[DOWN, In::Up, In::Ready(1), In::No(1)], PLAY),
            (&[DOWN, In::Ready(1), In::Up, In::Late], PLAY),
            (&[DOWN, In::No(1), In::Up], PULL),
            (&[DOWN, In::Move { at: (110, 100) }, In::Up], PULL),
            (&[DOWN, In::Ready(1), In::Move { at: (100, 90) }, In::Up], PULL),
            (&[DOWN, In::Other, In::Up], PULL),
            (&[DOWN, In::Up, DOWN, In::Up], PLAY),
            (&[DOWN, In::Up, In::Other], PLAY),
            (&[DOWN, In::Up, In::Ready(1), In::Other], PLAY),
            (&[DOWN, In::Late, In::Up], PLAY),
            (&[DOWN, In::Ready(1), In::Late, In::Up], PLAY),
            (&[In::Key, In::Other], Do::PlayKey { menu: 1 }),
            (&[In::Key, In::Ready(1), In::Other], Do::PlayKey { menu: 1 }),
            (&[In::Key, In::Late], Do::PlayKey { menu: 1 }),
            (&[In::Key, In::No(1)], Do::PlayKey { menu: 1 }),
            (&[In::Key, In::Ready(1), In::Late], Do::PlayKey { menu: 1 }),
        ] {
            let (does, kept, g) = run(ways);
            assert_eq!(does.iter().filter(|d| matches!(d, Do::Play { .. } | Do::PlayKey { .. })).collect::<Vec<_>>(), [&played], "{ways:?}");
            assert_eq!(g.state, State::Idle, "{ways:?}");
            // If only the press was played, the button going up really has to reach Explorer.
            if played == PULL {
                assert_eq!(kept.last(), Some(&false), "{ways:?}");
            }
        }
    }
    #[test]
    fn a_click_elsewhere_never_overtakes_the_one_that_is_held_back() {
        for before in [&[DOWN, In::Up][..], &[DOWN, In::Up, In::Ready(1)]] {
            let (mut g, mut does) = (Gate::default(), vec![]);
            for i in before {
                g.put(*i, &mut does);
            }
            does.clear();
            // It is played while the other button waits for our answer, so it comes first.
            assert!(!g.put(In::Other, &mut does));
            assert_eq!(does, [Do::NoTimer, PLAY], "{before:?}");
        }
    }
    #[test]
    fn a_press_that_never_ends_is_given_back_as_a_whole_click() {
        let (does, kept, g) = run(&[DOWN, In::Late, In::Move { at: (300, 100) }, In::Up]);
        assert_eq!(does, [Do::Ask { menu: 1, at: P }, Do::Timer(HOLDING), PLAY]);
        assert_eq!((kept, g.state), (vec![true, false, false, true], State::Idle), "the button going up was played already");
        // It went up where we did not see it: the next press is one like any other.
        let (does, ..) = run(&[DOWN, In::Late, DOWN]);
        assert_eq!(does[3], Do::Ask { menu: 2, at: P });
    }
    #[test]
    fn what_is_not_over_files_is_never_touched() {
        let (does, kept, _) = run(&[In::Down { at: P, ours: false }, In::Move { at: (300, 300) }, In::Up, In::Up, In::Other, In::Late, In::Ready(7), In::No(7), In::Shown(7)]);
        assert!(does.is_empty() && kept.iter().all(|k| !k));
    }
    #[test]
    fn answers_about_an_older_click_do_not_count() {
        let (does, ..) = run(&[DOWN, In::Up, In::Late, DOWN, In::Up, In::Ready(1), In::No(1), In::Shown(1)]);
        assert_eq!(does.last(), Some(&Do::Timer(PATIENCE)));
        assert!(!does.contains(&Do::Show(1)) && !does.contains(&Do::Show(2)));
    }
    /// Any order of what can happen: each kept press ends in exactly one menu, ours or that of Windows.
    #[test]
    fn no_order_of_events_loses_a_menu() {
        let all =
            [DOWN, In::Down { at: P, ours: false }, In::Up, In::Move { at: (150, 100) }, In::Other, In::Key, In::Ready(1), In::Ready(2), In::No(1), In::No(2), In::Shown(1), In::Shown(2), In::Late];
        let mut n = 0usize;
        let mut stack: Vec<Vec<In>> = all.iter().map(|i| vec![*i]).collect();
        while let Some(way) = stack.pop() {
            // At the end the button goes up, and the clock runs out if one is running.
            let mut whole = way.clone();
            whole.extend([In::Up, In::Late]);
            let (does, _, g) = run(&whole);
            assert_eq!(g.state, State::Idle, "{whole:?}");
            let asked = does.iter().filter(|d| matches!(d, Do::Ask { .. } | Do::AskKey { .. })).count();
            let mut ends = 0;
            for m in 1..=g.last {
                let played = does.iter().filter(|d| matches!(d, Do::Play { menu, .. } | Do::PlayKey { menu } if *menu == m)).count();
                // Only one that was asked to be shown can have been.
                let shown = whole.contains(&In::Shown(m)) && does.contains(&Do::Show(m)) && played == 0;
                assert_eq!(played + shown as usize, 1, "{m} in {whole:?}: {does:?}");
                ends += 1;
            }
            assert_eq!(asked, ends);
            n += 1;
            if way.len() < 4 {
                stack.extend(all.iter().map(|i| [&way[..], &[*i]].concat()));
            }
        }
        assert!(n > 10_000);
    }
}
