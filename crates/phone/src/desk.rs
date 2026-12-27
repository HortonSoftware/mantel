//! What the phone shows and what was dismissed. Hears what is said and says what has to be done; it has no line, no clock and no
//! disk, so recorded conversations can be played with it.

use crate::talk::*;
use crate::when::{HOUR, MINUTE, SECOND};
use std::collections::{BTreeMap, HashMap};

/// Told how a dismissal ended, once.
pub type Answer = Box<dyn FnOnce(Result<(), &'static str>) + Send>;

/// Now.
#[derive(Clone, Copy, Debug, Default)]
pub struct At {
    /// Milliseconds since 1970.
    pub clock: u64,
    /// Milliseconds since some time or other. Nobody can set it, so it tells how long something took.
    pub run: u64,
}

/// What the engine has to do.
#[derive(Debug, PartialEq)]
pub enum Out {
    Say(Say),
    /// For our record.
    Note(Line),
    /// The record of the phone.
    Heard(Vec<Line>),
    /// How the phone is called and where it may be found.
    Known {
        name: String,
        addresses: Vec<String>,
    },
    /// The phone does not answer any more, or not in our language.
    Close,
    /// The phone has ended the pairing.
    Forgotten,
}

/// A phone that is there answers within this, also from its sleep. Otherwise the line is dead, whatever Windows thinks.
pub const SILENCE: u64 = 20 * SECOND;
/// Less patience after the network has changed, because then it is likely.
const PING: u64 = 8 * SECOND;
/// How long a test goes on, and how often it asks.
pub const TEST: u64 = 10 * HOUR;
pub const EVERY: u64 = 20 * MINUTE;
/// More than Android lets the apps show in all is no phone.
const MOST: usize = 2000;

#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    pub notice: Notice,
    /// It has just happened. What the first look or a late one brings is history.
    pub card: bool,
}

struct Asked {
    id: String,
    since: At,
    trial: bool,
    answer: Option<Answer>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Test {
    pub until: u64,
    pub next: u64,
}

#[derive(Default)]
pub struct Desk {
    notices: BTreeMap<String, Held>,
    /// Dismissed here, by stamp, and not yet confirmed. It is said again whenever the phone comes back.
    away: HashMap<String, u64>,
    /// Hidden only here, by stamp, because the phone would not let them go.
    hidden: HashMap<String, u64>,
    asked: HashMap<u64, Asked>,
    ping: Option<(u64, u64)>,
    /// Whoever waits for the record of the phone, and until when.
    records: Vec<(u64, Answer)>,
    n: u64,
    pub up: bool,
    /// Whether the phone may see notifications, and whether it may work while it is idle.
    pub access: Option<bool>,
    pub unrestricted: Option<bool>,
    pub test: Option<Test>,
    /// The phone may not post test notifications.
    pub no_test: bool,
    pub seen: u64,
    closing: bool,
}

fn note(at: At, what: What) -> Line {
    Line { n: 0, at: at.clock, what, ms: None, state: None, trial: false }
}

impl Desk {
    /// `seen`: the last line of the record of the phone that we have.
    pub fn new(seen: u64) -> Self {
        Self { seen, ..Self::default() }
    }
    /// What is to be seen, in no order.
    pub fn notices(&self) -> impl Iterator<Item = &Held> {
        self.notices.values().filter(|h| {
            let gone = |m: &HashMap<String, u64>| m.get(&h.notice.id) == Some(&h.notice.stamp);
            !gone(&self.away) && !gone(&self.hidden)
        })
    }
    fn number(&mut self) -> u64 {
        self.n += 1;
        self.n
    }

    /// The first line of a new conversation.
    pub fn hello(&self, name: &str) -> Say {
        Say::Hello { version: VERSION, name: name.into(), seen: Some(self.seen), addresses: Vec::new(), access: None, unrestricted: None }
    }

    pub fn hear(&mut self, say: Say, at: At) -> Vec<Out> {
        let mut out = Vec::new();
        match say {
            Say::Hello { version: VERSION, name, addresses, access, unrestricted, .. } => {
                self.up = true;
                self.closing = false;
                (self.access, self.unrestricted, self.no_test) = (access, unrestricted, false);
                out.push(Out::Known { name, addresses });
                out.push(Out::Note(note(at, What::Up)));
            }
            // Before its hello nothing else counts.
            _ if !self.up => return vec![Out::Close],
            Say::Hello { .. } | Say::Refused { .. } => out.push(Out::Close),
            Say::All { notices } => self.all(notices, at, &mut out),
            Say::Posted { n, notice } => {
                out.push(Out::Say(Say::Got { n }));
                match notice.trial {
                    Some(Trial::Here) => self.dismiss(notice.id, notice.stamp, true, None, at, &mut out),
                    Some(Trial::There) => {}
                    None if self.notices.len() < MOST || self.notices.contains_key(&notice.id) => {
                        let before = self.notices.get(&notice.id).filter(|h| h.notice.time == notice.time);
                        let card = before.map_or(!notice.quiet, |h| h.card);
                        self.notices.insert(notice.id.clone(), Held { notice, card });
                    }
                    None => {}
                }
            }
            Say::Removed { n, id } => {
                self.drop(&id);
                out.push(Out::Say(Say::Got { n }));
            }
            Say::Access { on } => self.access = Some(on),
            Say::Dismissed { n, how, state } => self.dismissed(n, how, state, at, &mut out),
            Say::Pong { n, .. } => {
                self.ping.take_if(|(p, _)| *p == n);
            }
            Say::Tried { ok, .. } => {
                if !ok {
                    out.push(Out::Note(note(at, What::Missed)));
                    self.no_test = true;
                    self.test = None;
                }
            }
            Say::Record { lines: Some(lines), .. } => {
                if let Some(l) = lines.last() {
                    self.seen = l.n;
                    out.push(Out::Heard(lines));
                }
                self.records.drain(..).for_each(|(_, a)| a(Ok(())));
            }
            Say::Forget => out.push(Out::Forgotten),
            _ => {}
        }
        out
    }

    fn all(&mut self, notices: Vec<Notice>, at: At, out: &mut Vec<Out>) {
        let mut before = std::mem::take(&mut self.notices);
        for notice in notices.into_iter().filter(|n| n.trial.is_none()).take(MOST) {
            // One that came out as a card stays one, so that it does not change while it is seen.
            let card = before.remove(&notice.id).is_some_and(|h| h.card && h.notice.time == notice.time);
            self.notices.insert(notice.id.clone(), Held { notice, card });
        }
        let there = |id: &String, stamp: &mut u64| self.notices.get(id).is_some_and(|h| h.notice.stamp == *stamp);
        self.away.retain(there);
        self.hidden.retain(there);
        // Dismissed while the phone was not there. It may also have got lost on the way.
        let asked: Vec<&String> = self.asked.values().map(|a| &a.id).collect();
        let mut again: Vec<(String, u64)> = self.away.iter().filter(|(id, _)| !asked.contains(id)).map(|(id, s)| (id.clone(), *s)).collect();
        again.sort();
        for (id, stamp) in again {
            self.dismiss(id, stamp, false, None, at, out);
        }
    }

    fn drop(&mut self, id: &str) {
        self.notices.remove(id);
        self.away.remove(id);
        self.hidden.remove(id);
    }

    fn dismiss(&mut self, id: String, stamp: u64, trial: bool, answer: Option<Answer>, at: At, out: &mut Vec<Out>) {
        let n = self.number();
        self.asked.insert(n, Asked { id: id.clone(), since: at, trial, answer });
        out.push(Out::Say(Say::Dismiss { n, id, stamp }));
    }

    fn dismissed(&mut self, n: u64, how: How, state: State, at: At, out: &mut Vec<Out>) {
        let Some(asked) = self.asked.remove(&n) else { return };
        let ms = (how == How::Done).then(|| at.run.saturating_sub(asked.since.run));
        if ms.is_some() {
            out.push(Out::Note(Line { ms, state: Some(state), trial: asked.trial, ..note(at, What::Dismissed) }));
        }
        let mut answer = Ok(());
        match how {
            _ if asked.trial => out.push(Out::Say(Say::Record { seen: Some(self.seen), lines: None })),
            How::Done | How::Missing => self.drop(&asked.id),
            How::Newer => drop(self.away.remove(&asked.id)),
            How::Kept => {
                // The next time it is only hidden here, or nobody could get rid of it.
                self.away.remove(&asked.id);
                if let Some(h) = self.notices.get_mut(&asked.id) {
                    h.notice.dismissable = false;
                }
                answer = Err("The phone did not let it go.");
            }
        }
        if let Some(a) = asked.answer {
            a(answer);
        }
    }

    /// The person dismisses one.
    pub fn hide(&mut self, id: &str, at: At, answer: Answer) -> Vec<Out> {
        let mut out = Vec::new();
        match self.notices.get(id).map(|h| (h.notice.stamp, h.notice.dismissable)) {
            Some((stamp, true)) => {
                // Twice in a row is once.
                let new = self.away.insert(id.into(), stamp) != Some(stamp);
                if new && self.up {
                    self.dismiss(id.into(), stamp, false, Some(answer), at, &mut out);
                } else {
                    answer(Ok(()));
                }
            }
            Some((stamp, false)) => {
                self.hidden.insert(id.into(), stamp);
                answer(Ok(()));
            }
            None => answer(Ok(())),
        }
        out
    }

    /// Is the phone still there? Asked when something makes that doubtful, never at intervals.
    pub fn check(&mut self, at: At) -> Vec<Out> {
        if !self.up || self.ping.is_some() {
            return Vec::new();
        }
        let n = self.number();
        self.ping = Some((n, at.clock + PING));
        vec![Out::Say(Say::Ping { n })]
    }

    /// Answers when the record of the phone has come, or could not.
    pub fn ask_record(&mut self, at: At, answer: Answer) -> Vec<Out> {
        if !self.up {
            answer(Err("The phone is not there."));
            return Vec::new();
        }
        self.records.push((at.clock + 5 * SECOND, answer));
        vec![Out::Say(Say::Record { seen: Some(self.seen), lines: None })]
    }

    pub fn start_test(&mut self, at: At) -> Vec<Out> {
        self.test = Some(Test { until: at.clock + TEST, next: at.clock });
        self.no_test = false;
        let mut out = vec![Out::Note(note(at, What::Test))];
        out.extend(self.tick(at));
        out
    }

    /// Does what is due.
    pub fn tick(&mut self, at: At) -> Vec<Out> {
        let mut out = Vec::new();
        let now = at.clock;
        while let Some(i) = self.records.iter().position(|(until, _)| *until <= now) {
            (self.records.swap_remove(i).1)(Err("The phone does not answer."));
        }
        let silent = self.ping.is_some_and(|(_, until)| until <= now) || self.asked.values().any(|a| a.since.clock + SILENCE <= now);
        if silent && !self.closing {
            self.closing = true;
            out.push(Out::Close);
        }
        self.test.take_if(|t| t.until <= now);
        if let Some(t) = self.test.filter(|t| t.next <= now) {
            // From now, not from when it was due: a PC that slept does not do all of them at once.
            self.test = Some(Test { next: now + EVERY, ..t });
            if self.up {
                let n = self.number();
                out.push(Out::Say(Say::Try { n }));
            } else {
                out.push(Out::Note(note(at, What::Missed)));
            }
        }
        out
    }
    /// When `tick` has something to do again.
    pub fn due(&self) -> Option<u64> {
        let silence = self.asked.values().map(|a| a.since.clock + SILENCE).chain(self.ping.map(|p| p.1)).filter(|_| !self.closing);
        silence.chain(self.records.iter().map(|r| r.0)).chain(self.test.iter().flat_map(|t| [t.next, t.until])).min()
    }

    /// The line has ended. What was dismissed stays dismissed and is said again.
    pub fn down(&mut self, at: At) -> Vec<Out> {
        if !self.up {
            return Vec::new();
        }
        self.up = false;
        self.closing = false;
        self.ping = None;
        let mut out = Vec::new();
        for (_, a) in self.asked.drain() {
            out.push(Out::Note(Line { trial: a.trial, ..note(at, What::Dismissed) }));
            if let Some(answer) = a.answer {
                answer(Ok(()));
            }
        }
        self.records.drain(..).for_each(|(_, a)| a(Err("The phone is not there.")));
        out.push(Out::Note(note(at, What::Down)));
        out
    }
}
