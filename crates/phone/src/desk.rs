//! What the phone shows and what was dismissed. Hears what is said and says what has to be done; it has no line, no clock and no
//! disk, so recorded conversations can be played with it.

use crate::parcels::{End, Go, Parcel, Parcels, Way};
use crate::remote::{Heard, Remote};
use crate::talk::*;
use crate::when::{HOUR, MINUTE, SECOND};
use mantel_protocol::Value;
use std::collections::{BTreeMap, HashMap};

/// Told how a dismissal ended, once.
pub type Answer = Box<dyn FnOnce(Result<(), &'static str>) + Send>;

/// How something ended that must not happen twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    Done,
    Not(&'static str),
    /// Perhaps it has happened.
    Unsure,
}
pub type Tell = Box<dyn FnOnce(Fate) + Send>;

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
    /// Text for the clipboard. Then `copied` wants to know how it went.
    Copy {
        n: u64,
        text: String,
        secret: bool,
    },
    /// The phone looks at something else now, or not any more: see [`Desk::remote`].
    Look,
    /// The lane for small pictures: a new one, or none.
    Browse(bool),
    /// Of what plays.
    Press {
        what: String,
        value: Option<f64>,
    },
    /// These three are answered with `did`, or with `shots`.
    Do {
        n: u64,
        what: String,
        id: Option<String>,
    },
    Remove {
        n: u64,
        key: String,
    },
    Shots {
        n: u64,
        before: Option<String>,
        limit: usize,
    },
    /// It becomes a parcel with this number, or `did` says why not.
    Fetch {
        n: u64,
        key: String,
    },
    /// Open a lane for this one. Then `ended` wants to know how it went.
    Begin(Way, Parcel),
    /// Close the lane with this id.
    CloseLane(String),
    /// The phone does not answer any more, or not in our language.
    Close,
    /// The phone has ended the pairing.
    Forgotten,
}

/// A phone that is there answers within this, also from its sleep. Otherwise the line is dead, whatever Windows thinks.
pub const SILENCE: u64 = 20 * SECOND;
/// Less patience after the network has changed, because then it is likely.
const PING: u64 = 8 * SECOND;
/// So long after the line broke the phone is still asked what became of an answer.
pub const DOUBT: u64 = MINUTE;
const AWAY: &str = "The phone is not there.";
const OLD: &str = "The app on the phone is too old for that.";
/// The button of a text that was not sent.
const COPY: &str = "copy";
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

/// An answer that is on its way. It is said once. After that the phone is only asked about it.
struct Sending {
    n: u64,
    /// When something was said about it on this line.
    since: u64,
    /// Set when the line broke.
    until: Option<u64>,
    /// Of the app that it was said to.
    life: String,
    act: String,
    text: Option<String>,
    /// What it was an answer to.
    notice: Notice,
    tell: Option<Tell>,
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
    /// What the app on the phone can do.
    can: Vec<String>,
    life: String,
    /// By `once`.
    sends: BTreeMap<String, Sending>,
    /// Those that only we tell: something copied, or an answer that did not get through and whose notification has gone.
    ours: BTreeMap<String, Held>,
    pub ringing: bool,
    rings: Vec<(u64, Answer)>,
    clips: HashMap<u64, (u64, Answer)>,
    /// What the phone sees of the PC.
    pub remote: Remote,
    pub parcels: Parcels,
    /// The phone wants small pictures.
    pub browsing: bool,
    /// Counts the conversations, so that no answer goes to another one than the question came from.
    pub round: u64,
}
fn told(go: Vec<Go>) -> impl Iterator<Item = Out> {
    go.into_iter().map(|g| match g {
        Go::Begin(way, p) => Out::Begin(way, p),
        Go::Close(id) => Out::CloseLane(id),
        Go::Say(s) => Out::Say(s),
    })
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
        let phone = self.notices.values().filter(|h| {
            let gone = |m: &HashMap<String, u64>| m.get(&h.notice.id) == Some(&h.notice.stamp);
            !gone(&self.away) && !gone(&self.hidden)
        });
        phone.chain(self.ours.values())
    }
    pub fn can(&self, what: &str) -> bool {
        self.up && self.can.iter().any(|c| c == what)
    }
    fn number(&mut self) -> u64 {
        self.n += 1;
        self.n
    }

    /// The first line of a new conversation.
    pub fn hello(&self, name: &str) -> Say {
        Say::Hello {
            version: VERSION,
            name: name.into(),
            seen: Some(self.seen),
            addresses: Vec::new(),
            access: None,
            unrestricted: None,
            can: [ANSWER, RING, CLIP, MEDIA, DO, SHOTS, FILES].map(String::from).into(),
            life: None,
        }
    }

    pub fn hear(&mut self, say: Say, at: At) -> Vec<Out> {
        let mut out = Vec::new();
        match say {
            Say::Hello { version: VERSION, name, addresses, access, unrestricted, can, life, .. } => {
                self.up = true;
                self.closing = false;
                self.round += 1;
                (self.access, self.unrestricted, self.no_test) = (access, unrestricted, false);
                (self.can, self.life) = (can, life.unwrap_or_default());
                self.ask_after(at, &mut out);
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
            Say::Answered { n, how } => {
                if let Some(once) = self.sends.iter().find(|(_, s)| s.n == n).map(|(o, _)| o.clone()) {
                    self.finish(&once, how, at);
                }
            }
            Say::Ringing { on, may } => {
                self.ringing = on;
                self.rings.drain(..).for_each(|(_, a)| a(if may { Ok(()) } else { Err("On the phone, Mantel may not post notifications.") }));
            }
            Say::Clip { n, text, secret } => out.push(Out::Copy { n, text, secret }),
            Say::Taken { n, ok } => {
                if let Some((_, a)) = self.clips.remove(&n) {
                    a(if ok { Ok(()) } else { Err("The phone did not take it.") });
                }
            }
            Say::Forget => out.push(Out::Forgotten),
            Say::Watch { media, pc } => {
                if (self.remote.media, self.remote.pc) != (media, pc) {
                    self.remote.watch(media, pc);
                    out.push(Out::Look);
                }
            }
            Say::Press { what, value, .. } => out.push(Out::Press { what, value }),
            Say::Cover { id, jpeg: None } => out.extend(self.remote.cover(&id).map(Out::Say)),
            Say::Do { n, what, id } => out.push(Out::Do { n, what, id }),
            Say::Remove { n, key } => out.push(Out::Remove { n, key }),
            Say::Shots { n, before, limit, files: None, .. } => out.push(Out::Shots { n, before, limit: limit.unwrap_or(60).clamp(1, PAGE) }),
            Say::Browse { on } => {
                self.browsing = on;
                out.push(Out::Browse(on));
            }
            Say::Fetch { n, key } => out.push(Out::Fetch { n, key }),
            Say::Offer { id, name, mime, size } => out.extend(told(self.parcels.offer(Parcel { id, name, mime, size, ..Parcel::default() }, at))),
            Say::Withdraw { id } => out.extend(told(self.parcels.withdrawn(&id, at))),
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

    /// Presses a button of a notification. `once`: random. `tell` hears how it ended, also if the line breaks on the way.
    pub fn answer(&mut self, id: &str, act: &str, text: Option<String>, once: String, at: At, tell: Tell) -> Vec<Out> {
        let no = |tell: Tell, why| {
            tell(Fate::Not(why));
            Vec::new()
        };
        if !self.up {
            return no(tell, AWAY);
        }
        let Some(notice) = self.notices.get(id).map(|h| h.notice.clone()) else { return no(tell, "It is gone from the phone.") };
        let Some(asks) = notice.acts.iter().find(|a| a.id == act).map(|a| a.text) else { return no(tell, "That is not possible any more.") };
        let text = text.filter(|t| asks && !t.trim().is_empty());
        if asks && text.is_none() {
            return no(tell, "There is nothing to send.");
        }
        if self.sends.values().any(|s| s.notice.id == id && s.act == act) {
            return no(tell, "The one before is still on its way.");
        }
        let n = self.number();
        let say = Say::Answer { n, id: id.into(), stamp: notice.stamp, act: act.into(), text: text.clone(), once: once.clone() };
        self.sends.insert(once, Sending { n, since: at.clock, until: None, life: self.life.clone(), act: act.into(), text, notice, tell: Some(tell) });
        vec![Out::Say(say)]
    }
    /// The line is back: what became of what was on its way?
    fn ask_after(&mut self, at: At, out: &mut Vec<Out>) {
        let mut n = self.n;
        for (once, s) in &mut self.sends {
            n += 1;
            (s.n, s.since) = (n, at.clock);
            out.push(Out::Say(Say::Asked { n, once: once.clone(), life: s.life.clone() }));
        }
        self.n = n;
    }
    fn finish(&mut self, once: &str, how: Went, at: At) {
        let Some(mut s) = self.sends.remove(once) else { return };
        let fate = match how {
            Went::Done => Fate::Done,
            Went::Missing => Fate::Not("It is gone from the phone."),
            Went::Newer => Fate::Not("It has changed on the phone."),
            Went::Refused => Fate::Not("The app on the phone did not take it."),
            Went::Never => Fate::Not("The connection broke before it was sent."),
            Went::Lost => Fate::Unsure,
        };
        let id = &s.notice.id;
        if let Some(text) = &s.text {
            // For somebody else the field is another one, and what was typed is out of sight there.
            let shown = self.notices().any(|h| h.notice.id == *id && h.notice.acts.iter().any(|a| a.id == s.act));
            match fate {
                // Until the app says so itself. Many do. What has come meanwhile is not covered up.
                Fate::Done => {
                    if let Some(h) = self.notices.get_mut(id).filter(|h| h.notice == s.notice) {
                        h.notice.text = format!("You: {text}");
                        h.notice.lines.push(h.notice.text.clone());
                    }
                }
                // With its field the text would be lost.
                _ if !shown => {
                    let word = if fate == Fate::Unsure { "Perhaps sent" } else { "Not sent" };
                    let own = Notice {
                        id: format!("own-{once}"),
                        text: format!("{word}: {text}"),
                        time: at.clock,
                        acts: vec![Act { id: COPY.into(), label: "Copy".into(), text: false }],
                        lines: vec![text.clone()],
                        ..s.notice.clone()
                    };
                    self.keep(own);
                }
                _ => {}
            }
        }
        if let Some(t) = s.tell.take() {
            t(fate);
        }
    }
    fn keep(&mut self, notice: Notice) {
        // Nobody reads more than a few of these.
        if self.ours.len() >= 20 {
            let oldest = self.ours.iter().min_by_key(|(_, h)| h.notice.time).map(|(id, _)| id.clone());
            oldest.map(|id| self.ours.remove(&id));
        }
        self.ours.insert(notice.id.clone(), Held { notice, card: true });
    }
    /// The whole text of an answer that did not get through. The bar has room for two lines of it.
    pub fn unsent(&self, id: &str) -> Option<String> {
        self.ours.get(id)?.notice.lines.first().cloned()
    }
    /// The phone is not ours any more. Nobody will find out what became of what was on its way, and only those texts stay.
    pub fn give_up(&mut self, at: At) {
        self.notices.clear();
        for once in self.sends.keys().cloned().collect::<Vec<_>>() {
            self.finish(&once, Went::Lost, at);
        }
        let mut ours = std::mem::take(&mut self.ours);
        ours.retain(|_, h| !h.notice.lines.is_empty());
        // The lanes still have to say that they have ended.
        *self = Self { ours, round: self.round, parcels: std::mem::take(&mut self.parcels), remote: std::mem::take(&mut self.remote), ..Self::new(self.seen) };
    }

    /// Ring the phone, or stop it.
    pub fn ring(&mut self, on: bool, at: At, answer: Answer) -> Vec<Out> {
        if !self.can(RING) {
            answer(Err(if self.up { OLD } else { AWAY }));
            return Vec::new();
        }
        self.rings.push((at.clock + SILENCE, answer));
        let n = self.number();
        vec![Out::Say(Say::Ring { n, on })]
    }
    /// Text for the clipboard of the phone.
    pub fn give(&mut self, text: String, secret: bool, at: At, answer: Answer) -> Vec<Out> {
        let why = match () {
            _ if !self.up => AWAY,
            _ if !self.can(CLIP) => OLD,
            _ if text.is_empty() => "No text is copied.",
            _ if text.chars().count() > MAX_CLIP => "That is too long.",
            _ => {
                let n = self.number();
                self.clips.insert(n, (at.clock + SILENCE, answer));
                return vec![Out::Say(Say::Clip { n, text, secret })];
            }
        };
        answer(Err(why));
        Vec::new()
    }
    /// Files for the phone, looked at already.
    pub fn send(&mut self, files: Vec<Parcel>, at: At) -> Result<Vec<Out>, &'static str> {
        match () {
            _ if !self.up => return Err(AWAY),
            _ if !self.can(FILES) => return Err(OLD),
            _ if files.len() > self.parcels.room(Way::Out) => return Err("Too many files wait for the phone already."),
            _ => {}
        }
        Ok(files.into_iter().flat_map(|p| self.parcels.add(Way::Out, p, at)).collect::<Vec<_>>()).map(|go| told(go).collect())
    }
    /// What became of [`Out::Fetch`]. `round`: of the conversation in which it was asked for.
    pub fn fetched(&mut self, round: u64, n: u64, file: Result<Parcel, Why>, at: At) -> Vec<Out> {
        match file {
            _ if !self.here(round) => Vec::new(),
            Ok(_) if self.parcels.room(Way::Out) == 0 => self.did(round, n, Err(Why::Busy)),
            Ok(p) => told(self.parcels.add(Way::Out, Parcel { n: Some(n), ..p }, at)).collect(),
            Err(why) => self.did(round, n, Err(why)),
        }
    }
    pub fn here(&self, round: u64) -> bool {
        self.up && self.round == round
    }
    pub fn did(&self, round: u64, n: u64, how: Result<(), Why>) -> Vec<Out> {
        let say = Out::Say(Say::Did { n, ok: how.is_ok(), why: how.err() });
        self.here(round).then_some(say).into_iter().collect()
    }
    /// Of the app that is there.
    pub fn life(&self) -> &str {
        &self.life
    }
    pub fn shots(&self, round: u64, n: u64, files: Vec<Shot>, more: bool) -> Vec<Out> {
        let say = Out::Say(Say::Shots { n, before: None, limit: None, files: Some(files), more: Some(more) });
        self.here(round).then_some(say).into_iter().collect()
    }
    /// How a lane went.
    pub fn ended(&mut self, way: Way, id: &str, end: End, at: At) -> Vec<Out> {
        // Nobody has stopped it, and still it broke: that is a reason to ask whether the phone is there at all.
        let broke = matches!(end, End::Not { why: Why::Away | Why::Failed, .. }) && self.parcels.wanted(way, id);
        let mut out: Vec<Out> = told(self.parcels.ended(way, id, end, at)).collect();
        if broke {
            out.extend(self.check(at));
        }
        // With the line all this is known on the phone, and nobody would hear it.
        out.retain(|o| self.up || !matches!(o, Out::Say(_)));
        out
    }
    /// The person stops all that goes this way.
    pub fn stop_files(&mut self, way: Way, at: At) -> Vec<Out> {
        told(self.parcels.stop(way, at)).collect()
    }
    pub fn plays(&mut self, what: Heard, at: At) -> Vec<Out> {
        self.remote.hear(what, at.run).map(Out::Say).into_iter().collect()
    }
    /// A topic of another module, while the phone looks.
    pub fn topic(&mut self, topic: &str, data: &Value, sleeps: bool) -> Vec<Out> {
        self.remote.topic(topic, data, sleeps).into_iter().map(Out::Say).collect()
    }

    /// How `Out::Copy` went. `about`: some of it to be shown.
    pub fn copied(&mut self, n: u64, ok: bool, about: String, at: At) -> Vec<Out> {
        if ok {
            let title = "Copied from the phone".into();
            self.keep(Notice {
                id: "own-copied".into(),
                app: "Phone".into(),
                package: String::new(),
                title,
                text: about,
                time: at.clock,
                stamp: at.clock,
                group: None,
                dismissable: false,
                quiet: false,
                trial: None,
                acts: Vec::new(),
                lines: Vec::new(),
                site: None,
                stays: false,
            });
        }
        vec![Out::Say(Say::Taken { n, ok })]
    }

    /// The person dismisses one.
    pub fn hide(&mut self, id: &str, at: At, answer: Answer) -> Vec<Out> {
        let mut out = Vec::new();
        if self.ours.remove(id).is_some() || self.parcels.hide(id) {
            answer(Ok(()));
            return out;
        }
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
            answer(Err(AWAY));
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
        for once in self.sends.iter().filter(|(_, s)| s.until.is_some_and(|u| u <= now)).map(|(o, _)| o.clone()).collect::<Vec<_>>() {
            self.finish(&once, Went::Lost, at);
        }
        let silent = self.ping.is_some_and(|(_, until)| until <= now) || self.silences().any(|t| t <= now);
        if silent && !self.closing {
            self.closing = true;
            out.push(Out::Close);
        }
        self.parcels.tick(at);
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
    /// When the phone has been silent for too long, for each thing that it has to answer.
    fn silences(&self) -> impl Iterator<Item = u64> + '_ {
        let sends = self.sends.values().filter(|_| self.up).map(|s| s.since + SILENCE);
        self.asked.values().map(|a| a.since.clock + SILENCE).chain(sends).chain(self.rings.iter().map(|r| r.0)).chain(self.clips.values().map(|c| c.0))
    }
    /// When `tick` has something to do again.
    pub fn due(&self) -> Option<u64> {
        let silence = self.silences().chain(self.ping.map(|p| p.1)).filter(|_| !self.closing);
        silence.chain(self.sends.values().filter_map(|s| s.until)).chain(self.records.iter().map(|r| r.0)).chain(self.test.iter().flat_map(|t| [t.next, t.until])).chain(self.parcels.due()).min()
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
        if self.remote.media || self.remote.pc {
            self.remote.watch(false, false);
            out.push(Out::Look);
        }
        if std::mem::take(&mut self.browsing) {
            out.push(Out::Browse(false));
        }
        out.extend(told(self.parcels.down(at)));
        self.ringing = false;
        let waits = self.records.drain(..).chain(self.rings.drain(..)).map(|r| r.1).chain(self.clips.drain().map(|(_, c)| c.1));
        waits.for_each(|a| a(Err(AWAY)));
        // The phone may have it, and its word about it was lost.
        for s in self.sends.values_mut() {
            s.until.get_or_insert(at.clock + DOUBT);
        }
        out.push(Out::Note(note(at, What::Down)));
        out
    }
}
