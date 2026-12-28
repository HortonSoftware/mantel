//! When what is done. One thread takes turns: changes made here go out, then each part is looked at when its time has come,
//! and in between it sleeps. Commands only write down what is wanted and wake it. What Google has and what is still on its way
//! are kept apart, and put together for showing.

use crate::api::{pause, plain, Api, Auth, Fail};
use crate::calendar::{self, Calendars, Event};
use crate::http::Web;
use crate::keep::{random, File, Folder, Secret};
use crate::letter::{self, Letter};
use crate::lock;
use crate::mail::{self, Inbox, Mail};
use crate::outbox::{self, unclear, Change, Done, Due, Part, Seen, Stage, What, GUESTS, MOST_TRIES, PARTS};
use crate::pictures::{Picture, Refused};
use crate::sheet::{self, Place};
use crate::sign::{self, Account, Allowed, Ask, Cancel, Client, Places, Refusal};
use crate::tasks::{self, Lists, Task};
use crate::when::*;
use crate::{days, show, ID};
use mantel_protocol::page::PageAsk;
use mantel_protocol::{names, Hub};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Fetches a picture from the web, on the thread that asks. It ends early once the second one says so.
type Fetch = Box<dyn Fn(&str, &dyn Fn() -> bool) -> Result<Picture, Refused> + Send + Sync>;
type Open = Box<dyn Fn(&str) -> std::io::Result<()> + Send + Sync>;

/// What the engine needs from the world, so that tests can give it another one.
pub struct World {
    pub web: Box<dyn Web>,
    pub places: Places,
    pub folder: PathBuf,
    pub hub: Hub,
    pub zone: Zone,
    pub now: Box<dyn Fn() -> u64 + Send + Sync>,
    /// From 0 to 1, for pauses that are not the same everywhere.
    pub chance: Box<dyn Fn() -> f64 + Send + Sync>,
    /// Opens a page for the person.
    pub open: Open,
    pub picture: Fetch,
    /// There is something to do before the time that the last turn named.
    pub wake: Box<dyn Fn() + Send + Sync>,
    /// The next reminder may be another one now, see [`Engine::tick`].
    pub wound: Box<dyn Fn() + Send + Sync>,
}

pub fn chance() -> f64 {
    random::<4>().map_or(0.5, |b| u32::from_le_bytes(b) as f64 / u32::MAX as f64)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// The person has not said which project to use.
    NoClient,
    Out,
    In,
    /// Google has ended the sign-in.
    Expired,
    /// Google does not know the project any more.
    BadClient,
}

/// How much of it the person sees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sight {
    Nothing,
    Something,
    Panel,
}

impl Sight {
    /// So often each part is looked at.
    fn every(self) -> u64 {
        match self {
            Sight::Panel => 30_000,
            Sight::Something => 2 * MINUTE,
            Sight::Nothing => 15 * MINUTE,
        }
    }
}

/// Why a part is not up to date.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    NotAllowed,
    NotOn,
    Late,
}

/// The rhythm of one part.
#[derive(Clone, Debug, Default)]
pub struct Pace {
    /// The last look, whatever came of it. 0: look as soon as possible.
    last: u64,
    /// The last that went well.
    pub ok: u64,
    chance: f64,
    /// Google wants to be left alone until then.
    hold: u64,
    /// The same, but only if it was Google who said so. Then it also counts for what somebody clicks.
    wait: u64,
    fails: u32,
    pub trouble: Option<Trouble>,
}

impl Pace {
    fn due(&self, sight: Sight, now: u64) -> u64 {
        // After the clock was put back, the last look would lie ahead.
        let next = if self.last == 0 || self.last > now { 0 } else { self.last + (sight.every() as f64 * (0.75 + self.chance / 2.0)) as u64 };
        next.max(self.hold.min(now + DAY))
    }
    fn went_well(&mut self, now: u64, chance: f64) {
        *self = Pace { last: now, ok: now, chance, ..Pace::default() };
    }
    fn failed(&mut self, f: &Fail, now: u64, chance: f64) {
        self.last = now;
        self.fails += 1;
        let rest = pause(self.fails, chance);
        self.hold = now
            + match f {
                Fail::Wait(ms) => rest.max(*ms),
                Fail::NotAllowed | Fail::NotOn => HOUR,
                _ => rest,
            };
        if matches!(f, Fail::Wait(_)) {
            self.wait = self.hold;
        }
        self.trouble = match f {
            Fail::NotAllowed => Some(Trouble::NotAllowed),
            Fail::NotOn => Some(Trouble::NotOn),
            // One hiccup is nothing to tell.
            _ => (self.fails >= 3).then_some(Trouble::Late),
        };
    }
}

/// What outlives a restart. No text of a mail, no events and no tasks: those are fetched again, and only what is on its way
/// has to be here in full.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// This is of the person who is signed in now. Not sure right after a sign-in.
    pub sure: bool,
    /// Whose it is.
    pub owner: Option<String>,
    pub history: Option<String>,
    pub newest: u64,
    /// Mails with a notice.
    pub noticed: Vec<String>,
    /// Reminders that were dismissed, and which one of the event it was.
    pub dismissed: BTreeMap<String, u64>,
    pub changes: Vec<Change>,
    pub next: u64,
    /// Whose pictures from the web are shown at once, the last one last. Anybody can write such an address into a mail, so this is for
    /// comfort and protects nobody.
    pub senders: Vec<String>,
}
/// So many of them.
const SENDERS: usize = 1000;

pub struct Said {
    pub title: &'static str,
    pub text: String,
    pub time: u64,
}

pub struct State {
    pub client: Option<Client>,
    pub phase: Phase,
    account: Option<Account>,
    auth: Option<Arc<Auth>>,
    pub kept: Kept,
    pub calendars: Calendars,
    pub lists: Lists,
    pub inbox: Inbox,
    pub paces: [Pace; 3],
    /// Windows says there may be a way into the internet.
    pub line: bool,
    /// We found none, so many times, and try again then.
    pub unreachable: u32,
    again: u64,
    pub sight: Sight,
    pub asking: Option<Cancel>,
    /// Ticked here while the panel is open. They stay until it closes, so that a wrong tick can be taken back.
    pub ticked: BTreeMap<String, (String, Task)>,
    /// The first ids of tasks that were added here, by those of Google. The panel goes on with the first one while it is open:
    /// with another one the bar would take the row for another task, and close what the person is writing in it.
    firsts: HashMap<String, String>,
    /// So many conversations of the inbox are wanted.
    pub want: usize,
    /// The one that is open in the panel.
    pub letter: Option<Letter>,
    letters: u64,
    /// Pictures from the web are shown in every mail. Off until the setting is known, for what was fetched cannot be taken back.
    pub pictures: bool,
    /// The person is switching something on at Google. Until then it is looked at more often.
    switching: u64,
    pub said: BTreeMap<String, Said>,
    /// Notices that came out as cards, with their time.
    pub cards: HashMap<String, u64>,
    met: HashMap<String, u64>,
    /// Another one means that whatever was asked for the old one counts no more.
    age: u64,
    outs: u64,
    /// Signed out here, but Google could not be told yet. Only in memory.
    untold: Vec<Secret>,
    /// Other days that somebody has looked at, the last ones.
    looked: Vec<Looked>,
}

/// An event with what is still on its way.
pub struct Ahead {
    pub calendar: String,
    pub writable: bool,
    pub event: Event,
    /// Those of the calendar.
    pub usual: Vec<u64>,
}

/// A conversation as the person should see it.
pub struct Shown<'a> {
    pub id: &'a str,
    /// The newest one in the inbox.
    pub mail: &'a Mail,
    /// So many of it are in the inbox.
    pub count: usize,
    pub unread: bool,
}

pub struct Todo {
    pub list: String,
    pub id: String,
    pub task: Task,
    pub done: bool,
}

/// What was on these days at that time.
struct Looked {
    from: i64,
    until: i64,
    at: u64,
    found: calendar::Found,
}
/// So many of them, and for how long they are answered with.
const LOOKS: usize = 6;
const FRESH: u64 = 10 * MINUTE;
/// As many days as one look may be about.
const MOST_DAYS: i64 = 62;

fn index(part: Part) -> usize {
    part as usize
}
fn allows(a: Allowed, part: Part) -> bool {
    match part {
        Part::Calendar => a.calendar,
        Part::Tasks => a.tasks,
        Part::Mail => a.mail,
    }
}

/// A name for a notice about an event. The bar may write it down, so it must not hold an address.
pub fn event_notice(calendar: &str, id: &str) -> String {
    let hash = format!("{calendar}\n{id}").bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    format!("event-{hash:016x}")
}
pub fn mail_notice(id: &str) -> String {
    format!("mail-{id}")
}

impl State {
    pub fn allowed(&self) -> Allowed {
        self.account.as_ref().map(|a| a.allowed).unwrap_or_default()
    }
    pub fn allows(&self, part: Part) -> bool {
        allows(self.allowed(), part)
    }
    pub fn pace(&self, part: Part) -> &Pace {
        &self.paces[index(part)]
    }
    fn way(&self, now: u64) -> bool {
        self.line && self.again <= now
    }
    fn changes(&self) -> impl Iterator<Item = &What> {
        self.kept.changes.iter().map(|c| &c.what)
    }

    fn archived(&self, m: &Mail) -> bool {
        self.changes().any(|c| matches!(c, What::Archive { thread, until, .. } if *thread == m.thread && m.time <= *until))
    }
    fn is_unread(&self, m: &Mail) -> bool {
        let here = self.changes().filter_map(|c| if let What::Read { id, read, .. } = c { (*id == m.id).then_some(!read) } else { None }).last();
        here.unwrap_or(m.unread)
    }

    /// The unread mails as the person should see them, and how many there are in all.
    pub fn mails(&self) -> (Vec<&Mail>, u64) {
        let there = |m: &Mail| self.is_unread(m) && !self.archived(m);
        let left = self.inbox.mails.iter().filter(|m| there(m)).collect();
        let gone = self.inbox.known_unread().values().filter(|m| !there(m)).count() as u64;
        let again = self.inbox.talks.iter().flat_map(|t| &t.mails).filter(|m| m.inbox && !m.unread && there(m)).count() as u64;
        (left, (self.inbox.unread + again).saturating_sub(gone))
    }

    /// The conversations in the inbox, newest first.
    pub fn talks(&self) -> Vec<Shown<'_>> {
        let shown = self.inbox.talks.iter().filter_map(|t| {
            let mail = t.mails.iter().filter(|m| m.inbox && !self.archived(m)).max_by_key(|m| m.time)?;
            Some(Shown { id: &t.id, mail, count: t.mails.len(), unread: t.mails.iter().any(|m| self.is_unread(m)) })
        });
        let mut all: Vec<Shown> = shown.collect();
        all.sort_by(|a, b| b.mail.time.cmp(&a.mail.time).then_with(|| a.id.cmp(b.id)));
        all.truncate(self.want);
        all
    }

    /// Every mail that is known, some of them more than once.
    fn all_mails(&self) -> impl Iterator<Item = &Mail> {
        let open = self.letter.iter().flat_map(|l| &l.pages).map(|p| &p.mail);
        self.inbox.mails.iter().chain(self.inbox.talks.iter().flat_map(|t| &t.mails)).chain(open)
    }
    /// The conversation of a mail. `id` may also be that of the conversation itself.
    pub fn thread_of(&self, id: &str) -> Option<String> {
        self.all_mails().find(|m| m.id == id || m.thread == id).map(|m| m.thread.clone())
    }

    /// Whether this mail of the open conversation shows its pictures from the web.
    pub fn pictures_on(&self, id: &str) -> bool {
        let page = self.letter.as_ref().and_then(|l| l.pages.iter().find(|p| p.mail.id == id));
        page.is_some_and(|p| p.sheet.as_ref().is_some_and(|s| self.pictures || s.on || letter::sender(&p.mail).is_some_and(|a| self.kept.senders.contains(&a))))
    }

    /// Those of the days that are kept in step.
    pub fn events(&self, zone: Zone) -> Vec<Ahead> {
        self.with_changes(self.in_step(), zone)
    }
    fn in_step(&self) -> Vec<Ahead> {
        let mut all = Vec::new();
        for (id, c) in &self.calendars {
            let ahead = |event: Event| Ahead { calendar: id.clone(), writable: c.writable, event, usual: c.reminders.clone() };
            all.extend(c.events.values().cloned().map(ahead));
        }
        all
    }
    fn with_changes(&self, mut all: Vec<Ahead>, zone: Zone) -> Vec<Ahead> {
        for c in self.changes() {
            match c {
                What::AddEvent { calendar, id, title, start, end } if !all.iter().any(|a: &Ahead| a.event.id == *id) => {
                    let c = self.calendars.get(calendar);
                    let event = Event { id: id.clone(), title: title.clone(), start: *start, end: *end, link: None, etag: String::new(), guests: false, declined: false, reminders: None };
                    all.push(Ahead { calendar: calendar.clone(), writable: true, event, usual: c.map(|c| c.reminders.clone()).unwrap_or_default() });
                }
                What::SetEvent { calendar, id, title, time, .. } => {
                    for a in all.iter_mut().filter(|a| (&a.calendar, &a.event.id) == (calendar, id)) {
                        title.iter().for_each(|t| a.event.title = t.clone());
                        time.iter().for_each(|t| (a.event.start, a.event.end) = *t);
                    }
                }
                What::DeleteEvent { calendar, id, .. } => all.retain(|a| (&a.calendar, &a.event.id) != (calendar, id)),
                _ => {}
            }
        }
        // Whole days first, as in a calendar on paper.
        all.sort_by_key(|a| (a.event.start.begins(zone), matches!(a.event.start, Moment::At(_)), a.event.id.clone()));
        all
    }

    // --- other days ---

    /// Together with those of the days that were only looked at.
    pub fn everything(&self, zone: Zone) -> Vec<Ahead> {
        let mut all = self.in_step();
        let mut met = std::collections::HashSet::new();
        for l in self.looked.iter().rev() {
            for (id, events) in &l.found {
                let Some(c) = self.calendars.get(id) else { continue };
                // On the days that are kept in step, what is not there has gone.
                for e in events.values().filter(|e| !calendar::within(e, c.from, c.until, zone) && met.insert((id, &e.id))) {
                    all.push(Ahead { calendar: id.clone(), writable: c.writable, event: e.clone(), usual: c.reminders.clone() });
                }
            }
        }
        self.with_changes(all, zone)
    }
    pub fn event(&self, calendar: &str, id: &str) -> Option<&Event> {
        let far = || self.looked.iter().rev().find_map(|l| l.found.get(calendar)?.get(id));
        self.calendars.get(calendar)?.events.get(id).or_else(far)
    }
    /// The days that are kept in step in every calendar.
    pub fn window(&self) -> Option<(i64, i64)> {
        let all = || self.calendars.values().filter(|c| c.until > 0);
        Some((all().map(|c| c.from).max()?, all().map(|c| c.until).min()?)).filter(|(a, b)| a < b && self.pace(Part::Calendar).ok > 0)
    }
    fn knows(&self, from: i64, until: i64, now: u64) -> bool {
        let fresh = |l: &Looked| l.from <= from && until <= l.until && l.at <= now && now - l.at < FRESH;
        self.window().is_some_and(|(a, b)| a <= from && until <= b) || self.looked.iter().any(fresh)
    }
    fn keep_look(&mut self, new: Looked, zone: Zone) {
        // On these days it is the only one that counts now.
        self.looked.iter_mut().flat_map(|l| l.found.values_mut()).for_each(|events| events.retain(|_, e| !calendar::within(e, new.from, new.until, zone)));
        self.looked.retain(|l| (l.from, l.until) != (new.from, new.until));
        self.looked.push(new);
        self.looked.drain(..self.looked.len().saturating_sub(LOOKS));
    }
    /// Google has just said what this event is now. A null: it has gone.
    fn put_looked(&mut self, calendar: &str, id: &str, v: &Value, zone: Zone) {
        let new = calendar::read(v);
        for l in &mut self.looked {
            let Some(events) = l.found.get_mut(calendar) else { continue };
            events.remove(id);
            if let Some(e) = new.iter().find(|e| calendar::within(e, l.from, l.until, zone)) {
                events.insert(e.id.clone(), e.clone());
            }
        }
    }

    /// The id of a task as the panel has it.
    pub fn first_id<'a>(&'a self, id: &'a str) -> &'a str {
        self.firsts.get(id).map_or(id, String::as_str)
    }
    /// The id of a task as Google has it, if it has it already. `id` may be either.
    pub fn task_id<'a>(&'a self, id: &'a str) -> &'a str {
        self.firsts.iter().find(|f| f.1 == id).map_or(id, |f| f.0)
    }

    /// The open tasks, and those that were just ticked. First what is due, then in the order of the lists.
    pub fn tasks(&self) -> Vec<Todo> {
        let mut all: Vec<(usize, Todo)> = Vec::new();
        for (id, l) in &self.lists {
            all.extend(l.tasks.iter().map(|(t, task)| (l.place, Todo { list: id.clone(), id: t.clone(), task: task.clone(), done: false })));
        }
        for (id, (list, task)) in &self.ticked {
            if !all.iter().any(|t| t.1.id == *id) {
                all.push((self.lists.get(list).map_or(0, |l| l.place), Todo { list: list.clone(), id: id.clone(), task: task.clone(), done: true }));
            }
        }
        for c in self.changes() {
            match c {
                What::AddTask { list, id, title, due, .. } => {
                    let place = self.lists.get(list).map_or(0, |l| l.place);
                    // Ticked before Google has it, it would be there twice.
                    all.retain(|t| t.1.id != *id);
                    all.push((place, Todo { list: list.clone(), id: id.clone(), task: Task { title: title.clone(), due: *due, link: None }, done: false }));
                }
                What::SetTask { list, id, done, title, due, .. } => {
                    for (_, t) in all.iter_mut().filter(|t| (&t.1.list, &t.1.id) == (list, id)) {
                        done.iter().for_each(|d| t.done = *d);
                        title.iter().for_each(|n| t.task.title = n.clone());
                        due.iter().for_each(|d| t.task.due = d.day());
                    }
                }
                What::DeleteTask { list, id } => all.retain(|t| (&t.1.list, &t.1.id) != (list, id)),
                _ => {}
            }
        }
        all.retain(|t| !t.1.done || self.ticked.contains_key(&t.1.id));
        all.sort_by(|(a, x), (b, y)| (x.task.due.unwrap_or(i64::MAX), a, &x.task.title, &x.id).cmp(&(y.task.due.unwrap_or(i64::MAX), b, &y.task.title, &y.id)));
        all.into_iter().map(|t| t.1).collect()
    }

    /// The reminders that are up, with the moment of each. Without those that were dismissed.
    pub fn reminders(&self, now: u64, zone: Zone) -> Vec<(String, u64, Ahead)> {
        let up = |a: Ahead| {
            let id = event_notice(&a.calendar, &a.event.id);
            let t = calendar::reminded(&a.event, &a.usual, now, zone)?;
            (self.kept.dismissed.get(&id) != Some(&t)).then_some((id, t, a))
        };
        self.events(zone).into_iter().filter_map(up).collect()
    }

    fn say(&mut self, title: &'static str, text: String, now: u64) {
        self.kept.next += 1;
        self.said.insert(format!("change-{:08}", self.kept.next), Said { title, text, time: now });
        while self.said.len() > 20 {
            self.said.pop_first();
        }
    }

    /// Everything that came from Google goes. What is on its way stays.
    fn forget(&mut self) {
        self.age += 1;
        self.auth = None;
        self.account = None;
        (self.calendars, self.lists, self.inbox) = Default::default();
        self.paces = Default::default();
        (self.unreachable, self.again) = (0, 0);
        self.ticked.clear();
        self.firsts.clear();
        self.close();
        self.switching = 0;
        self.cards.clear();
        self.met.clear();
        self.looked.clear();
    }

    /// The panel is closed. The text of a mail does not outlive that. False: there was nothing to do.
    fn close(&mut self) -> bool {
        let more = std::mem::replace(&mut self.want, mail::SHOWN) != mail::SHOWN;
        self.letter.take().is_some() || more
    }

    /// Notices follow what is there.
    fn tidy(&mut self, now: u64, zone: Zone) {
        if self.sight != Sight::Panel {
            self.ticked.clear();
            self.firsts.clear();
            self.close();
        }
        if self.inbox.looked {
            let left: Vec<String> = self.mails().0.iter().map(|m| m.id.clone()).collect();
            self.kept.noticed.retain(|id| left.contains(id));
        }
        let up = self.reminders(now, zone);
        for (id, t, _) in &up {
            if self.met.insert(id.clone(), *t) != Some(*t) && now - t <= 2 * MINUTE {
                self.cards.insert(id.clone(), *t);
            }
        }
        // Only once the calendar is here, or a restart would bring back what was dismissed.
        if self.pace(Part::Calendar).ok > 0 && !self.kept.dismissed.is_empty() {
            let all: HashMap<String, u64> = self.events(zone).into_iter().filter_map(|a| Some((event_notice(&a.calendar, &a.event.id), calendar::reminded(&a.event, &a.usual, now, zone)?))).collect();
            self.kept.dismissed.retain(|id, t| all.get(id) == Some(t));
        }
        let noticed = &self.kept.noticed;
        self.cards.retain(|id, t| id.strip_prefix("mail-").is_some_and(|m| noticed.iter().any(|n| n == m)) || up.iter().any(|u| (&u.0, u.1) == (id, *t)));
        self.met.retain(|id, _| up.iter().any(|u| u.0 == *id));
    }

    /// When a part is to be looked at.
    fn due(&self, part: Part, now: u64) -> u64 {
        let p = self.pace(part);
        if p.trouble == Some(Trouble::NotOn) && self.sight == Sight::Panel && now < self.switching {
            return p.last + 20_000;
        }
        p.due(self.sight, now)
    }
    /// From when on Google can be asked whose the sign-in is. What is not switched on or not allowed is no reason to wait:
    /// another part may know it.
    fn askable(&self) -> u64 {
        let until = |p: &Pace| if matches!(p.trouble, Some(Trouble::NotOn | Trouble::NotAllowed)) { p.wait } else { p.hold };
        self.paces.iter().map(until).max().unwrap_or(0)
    }
    /// When there is something to ask or to send again.
    fn next(&self, now: u64) -> Option<u64> {
        let mut times = Vec::new();
        if self.phase == Phase::In && self.line {
            if self.kept.sure {
                for p in PARTS.into_iter().filter(|p| self.allows(*p) && !self.blocked(*p)) {
                    times.push(self.due(p, now));
                }
                for (i, c) in self.kept.changes.iter().enumerate() {
                    if self.first(i) && self.allows(c.what.part()) && self.ready(c) {
                        times.push(c.after.max(self.pace(c.what.part()).hold));
                    }
                }
            } else {
                // Until that is known a turn does nothing else.
                times.push(self.askable());
            }
            // Nothing goes without a way.
            times.iter_mut().for_each(|t| *t = (*t).max(self.again));
        }
        // Never at once: a mistake in here must not become a loop.
        times.into_iter().min().map(|t| t.max(now + 500))
    }
    /// When something to show changes by itself.
    fn next_shown(&self, now: u64, zone: Zone) -> Option<u64> {
        let mut times = Vec::new();
        let all = self.events(zone);
        if !all.is_empty() || self.lists.values().any(|l| !l.tasks.is_empty()) {
            times.push(zone.midnight(zone.day(now) + 1));
        }
        for a in &all {
            let e = &a.event;
            times.extend(calendar::reminds(e, &a.usual, now, zone));
            times.extend([e.start.begins(zone), e.end.begins(zone)].into_iter().filter(|t| *t > now));
        }
        times.into_iter().min().map(|t| t.max(now + 500))
    }
    /// No earlier change is about the same thing, or could be taken for it.
    fn first(&self, i: usize) -> bool {
        let c = &self.kept.changes;
        !c[..i].iter().any(|e| (e.what.part(), e.what.id()) == (c[i].what.part(), c[i].what.id()) || e.what.alike(&c[i].what))
    }
    /// Whether its list is still there has to be known before a task is added.
    fn ready(&self, c: &Change) -> bool {
        match &c.what {
            What::AddTask { .. } => c.stage == Stage::Sent || self.pace(Part::Tasks).ok > 0,
            _ => true,
        }
    }
    /// A task that may have been added must be found before others are read, or it would show up twice and be told apart no more.
    fn blocked(&self, part: Part) -> bool {
        part == Part::Tasks && self.kept.changes.iter().any(|c| c.stage == Stage::Sent && matches!(c.what, What::AddTask { .. }))
    }
}

/// Why a command was not done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct No(pub &'static str, pub &'static str);

const NOT_IN: No = No("signed_out", "Nobody is signed in to Google.");
const NOT_ALLOWED: No = No("not_allowed", "Mantel may not do that. Sign in again to allow it.");
const NOT_THERE: No = No("not_there", "It is not there any more.");
const NO_CALENDAR: No = No("no_calendar", "The calendar is not here yet.");
const NO_ANSWER: No = No("no_answer", "Google does not answer.");
const NOT_OPEN: No = No("not_open", "The mail is not open.");
const NO_PLACE: No = No("bad_input", "There is no such place in it.");
const NO_PICTURE: No = No("no_picture", "The picture could not be read.");
const PICTURES_OFF: No = No("pictures_off", "Pictures from the web are off for this mail.");
const NOT_WRITTEN: No = No("disk", "It could not be written to the disk, so nothing was changed.");

pub struct Engine {
    pub world: World,
    folder: Folder,
    state: Mutex<State>,
    turn: Mutex<()>,
    looking: Mutex<()>,
    /// For what Gmail keeps apart, and for the web. The one does not wait for the other: a server there may never answer.
    lines: Lines,
    web_lines: Lines,
}

/// A mail can have hundreds of pictures. No more than a few are asked for at once, and none twice at the same time. Here is which.
#[derive(Default)]
struct Lines(Mutex<Vec<String>>, Condvar);
struct Taken<'a>(&'a Lines, String);
impl Lines {
    const MOST: usize = 6;
    /// How soon somebody who waits sees that it is over.
    const LOOK: Duration = Duration::from_millis(50);
    /// None: it was over before it was its turn.
    fn take(&self, what: String, over: &dyn Fn() -> bool) -> Option<Taken<'_>> {
        let mut all = lock(&self.0);
        loop {
            if over() {
                return None;
            }
            if all.len() < Self::MOST && !all.contains(&what) {
                all.push(what.clone());
                return Some(Taken(self, what));
            }
            all = self.1.wait_timeout(all, Self::LOOK).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}
impl Drop for Taken<'_> {
    fn drop(&mut self) {
        lock(&self.0 .0).retain(|w| *w != self.1);
        self.0 .1.notify_all();
    }
}

struct Session {
    auth: Arc<Auth>,
    age: u64,
    allowed: Allowed,
    now: u64,
}

impl Engine {
    pub fn new(world: World) -> Engine {
        let folder = Folder::new(&world.folder);
        let client: Option<Client> = folder.read(File::Client);
        let account: Option<Account> = folder.read(File::Account);
        let kept: Kept = folder.read(File::State).unwrap_or_default();
        let auth = client.clone().zip(account.clone()).map(|(c, a)| Arc::new(Auth::new(c, a.refresh, None)));
        let phase = match (&client, &auth) {
            (None, _) => Phase::NoClient,
            (_, None) => Phase::Out,
            _ => Phase::In,
        };
        let inbox = Inbox { history: kept.history.clone(), newest: kept.newest, ..Inbox::default() };
        let state = State {
            client,
            phase,
            account: account.filter(|_| auth.is_some()),
            auth,
            kept,
            calendars: Calendars::new(),
            lists: Lists::new(),
            inbox,
            paces: Default::default(),
            line: true,
            unreachable: 0,
            again: 0,
            sight: Sight::Nothing,
            asking: None,
            ticked: BTreeMap::new(),
            firsts: HashMap::new(),
            want: mail::SHOWN,
            letter: None,
            letters: 0,
            switching: 0,
            said: BTreeMap::new(),
            cards: HashMap::new(),
            met: HashMap::new(),
            age: 0,
            outs: 0,
            pictures: false,
            untold: Vec::new(),
            looked: Vec::new(),
        };
        let engine = Engine { world, folder, state: Mutex::new(state), turn: Mutex::new(()), looking: Mutex::new(()), lines: Lines::default(), web_lines: Lines::default() };
        engine.publish(&lock(&engine.state));
        engine
    }

    fn now(&self) -> u64 {
        (self.world.now)()
    }
    /// Looks at the state, for the commands and for tests.
    pub fn with<T>(&self, f: impl FnOnce(&State) -> T) -> T {
        f(&lock(&self.state))
    }
    fn publish(&self, s: &State) {
        let items = show::items(s, self.now(), self.world.zone);
        if let Ok(v) = serde_json::to_value(items) {
            let _ = self.world.hub.set(&names::topic(ID, names::ITEMS), v);
        }
        if let Ok(v) = serde_json::to_value(days::known(s, self.now(), self.world.zone)) {
            let _ = self.world.hub.set(&names::topic(ID, mantel_protocol::days::DAYS), v);
        }
    }
    fn save(&self, s: &State) -> std::io::Result<()> {
        self.folder.write(File::State, &s.kept)
    }

    // --- told from outside ---

    pub fn sight(&self, sight: Sight) {
        let mut s = lock(&self.state);
        if s.sight != sight {
            s.sight = sight;
            if sight != Sight::Panel && s.close() {
                self.publish(&s);
            }
            drop(s);
            (self.world.wake)();
        }
    }

    /// Windows says whether there may be a way into the internet.
    pub fn line(&self, up: bool) {
        let mut s = lock(&self.state);
        s.line = up;
        // Whatever was wrong with the old way, this is a new one.
        (s.unreachable, s.again) = (0, 0);
        self.publish(&s);
        drop(s);
        (self.world.wake)();
    }

    /// The person wants to see how it is now. What Google asked for is respected all the same.
    pub fn refresh(&self) -> Result<(), No> {
        let mut s = lock(&self.state);
        if s.phase != Phase::In {
            return Err(NOT_IN);
        }
        s.again = 0;
        for p in &mut s.paces {
            p.last = 0;
            if matches!(p.trouble, Some(Trouble::NotOn)) {
                p.hold = 0;
            }
        }
        drop(s);
        (self.world.wake)();
        Ok(())
    }

    // --- signing in and out ---

    pub fn set_client(&self, id: &str, secret: &str) -> Result<(), No> {
        let client = Client::new(id, secret).map_err(|why| No("bad_client", why))?;
        let mut s = lock(&self.state);
        if s.client.as_ref() == Some(&client) {
            return Ok(());
        }
        // The sign-in belongs to the old one.
        if s.phase == Phase::In || s.asking.is_some() {
            return Err(No("signed_in", "Sign out first."));
        }
        self.folder.write(File::Client, &client).map_err(|_| NOT_WRITTEN)?;
        s.client = Some(client);
        s.phase = Phase::Out;
        self.publish(&s);
        Ok(())
    }

    /// Waits for the person, so it needs a thread of its own. `opened` gets the way to cancel it.
    pub fn sign_in(&self, within: Duration, opened: impl FnOnce(Cancel)) -> Result<(), Refusal> {
        let (client, outs) = {
            let mut s = lock(&self.state);
            // A second click means that the page of the first is lost.
            s.asking.take().iter().for_each(Cancel::cancel);
            (s.client.clone().ok_or(Refusal::BadClient)?, s.outs)
        };
        let ask = Ask::new(&self.world.places, &client).map_err(|_| Refusal::Local)?;
        let cancel = ask.canceller();
        {
            let mut s = lock(&self.state);
            s.asking = Some(cancel.clone());
            self.publish(&s);
        }
        let result = (self.world.open)(&ask.url).map_err(|_| Refusal::Local).and_then(|()| {
            opened(cancel.clone());
            ask.wait(within)
        });
        let result = result.and_then(|code| sign::exchange(&*self.world.web, &self.world.places, &client, code, self.now()));
        let mut s = lock(&self.state);
        if s.asking.as_ref().is_some_and(|c| c.same(&cancel)) {
            s.asking = None;
        }
        if let (Ok((account, _)), true) = (&result, s.outs != outs) {
            // Signed out in the meantime. That was the last word, so this one goes as well.
            drop(s);
            sign::revoke(&*self.world.web, &self.world.places, &account.refresh);
            return Err(Refusal::Cancelled);
        }
        let result = result.and_then(|(account, access)| {
            s.kept.sure = false;
            self.save(&s).and_then(|()| self.folder.write(File::Account, &account)).map_err(|_| Refusal::Local)?;
            s.forget();
            s.inbox = Inbox { history: s.kept.history.clone(), newest: s.kept.newest, ..Inbox::default() };
            s.auth = Some(Arc::new(Auth::new(client.clone(), account.refresh.clone(), Some(access))));
            s.account = Some(account);
            s.phase = Phase::In;
            Ok(())
        });
        self.publish(&s);
        drop(s);
        (self.world.wake)();
        result
    }

    pub fn cancel_sign_in(&self) {
        lock(&self.state).asking.iter().for_each(Cancel::cancel);
    }

    /// Everything here is gone when this returns, whatever Google says. True if Google has forgotten the sign-in, too. If not,
    /// signing out once more tells it again, as long as the program runs.
    pub fn sign_out(&self, client_too: bool) -> Result<bool, No> {
        let (tokens, gone) = {
            let mut s = lock(&self.state);
            s.outs += 1;
            s.asking.take().iter().for_each(Cancel::cancel);
            let mut tokens = std::mem::take(&mut s.untold);
            tokens.extend(s.auth.as_ref().map(|a| lock(&a.refresh).clone()));
            s.forget();
            s.kept = Kept::default();
            s.said.clear();
            let mut gone = self.folder.delete(File::Account).and(self.folder.delete(File::State));
            if client_too {
                s.client = None;
                gone = self.folder.delete(File::Client).and(gone);
            }
            s.phase = if s.client.is_some() { Phase::Out } else { Phase::NoClient };
            self.publish(&s);
            (tokens, gone)
        };
        (self.world.wake)();
        // Also if a file stayed: this is the only copy that is sure to be right, and with it Google makes the file worthless.
        let left: Vec<Secret> = tokens.into_iter().filter(|t| !sign::revoke(&*self.world.web, &self.world.places, t)).collect();
        let told = left.is_empty();
        lock(&self.state).untold.extend(left);
        gone.map_err(|_| match told {
            true => No("disk", "Signed out, but a file could not be deleted. Sign out once more."),
            false => No("disk", "Signed out here, but a file could not be deleted, and Google could not be told. Sign out once more."),
        })?;
        Ok(told)
    }

    /// Google has ended the sign-in. What is on its way waits for the next one.
    fn end(&self, s: &mut State, phase: Phase) {
        let _ = self.folder.delete(File::Account);
        s.forget();
        s.phase = phase;
    }

    // --- changes ---

    fn change(&self, make: impl FnOnce(&mut State) -> Result<Vec<What>, No>) -> Result<(), No> {
        let mut s = lock(&self.state);
        if s.phase != Phase::In {
            return Err(NOT_IN);
        }
        let before = s.kept.clone();
        for what in make(&mut s)? {
            if !s.allows(what.part()) {
                s.kept = before;
                return Err(NOT_ALLOWED);
            }
            let last = s.kept.changes.iter_mut().rev().find(|c| (c.what.part(), c.what.id()) == (what.part(), what.id()));
            if last.filter(|c| c.stage == Stage::Waiting).is_some_and(|c| c.what.merge(&what)) {
                continue;
            }
            s.kept.next += 1;
            let n = s.kept.next;
            s.kept.changes.push(Change { n, what, stage: Stage::Waiting, tries: 0, fails: 0, after: 0 });
        }
        if s.kept != before && self.save(&s).is_err() {
            s.kept = before;
            return Err(NOT_WRITTEN);
        }
        s.tidy(self.now(), self.world.zone);
        self.publish(&s);
        drop(s);
        (self.world.wake)();
        Ok(())
    }

    pub fn read_mail(&self, id: &str, read: bool) -> Result<(), No> {
        self.change(|_| Ok(vec![What::Read { id: id.into(), read, since: String::new() }]))
    }
    /// All mails of a conversation. `id` may be that of one of them.
    pub fn read_talk(&self, id: &str) -> Result<(), No> {
        self.change(|s| {
            let thread = s.thread_of(id).ok_or(NOT_THERE)?;
            let ids: BTreeSet<&str> = s.all_mails().filter(|m| m.thread == thread && s.is_unread(m)).map(|m| m.id.as_str()).collect();
            Ok(ids.into_iter().map(|id| What::Read { id: id.into(), read: true, since: String::new() }).collect())
        })
    }
    pub fn archive(&self, id: &str) -> Result<(), No> {
        let at = self.now();
        let mut gone = String::new();
        self.change(|s| {
            let thread = s.thread_of(id).ok_or(NOT_THERE)?;
            // With the conversation open, a reply that has come since is not in it.
            let open = s.letter.as_ref().filter(|l| l.thread == thread).and_then(|l| l.pages.iter().map(|p| p.mail.time).max());
            let until = open.or(s.all_mails().filter(|m| m.thread == thread).map(|m| m.time).max()).unwrap_or(0);
            gone = thread.clone();
            Ok(vec![What::Archive { id: id.into(), thread, until, at, ids: Vec::new(), since: String::new() }])
        })?;
        self.leave(&gone);
        Ok(())
    }

    /// Without a list it goes into the first one. Answers with the id that it has until Google gives one.
    pub fn add_task(&self, list: Option<&str>, title: &str, due: Option<i64>) -> Result<String, No> {
        let id = format!("new-{}", new_id()?);
        self.change(|s| {
            let list = match list {
                Some(l) => s.lists.contains_key(l).then(|| l.to_string()),
                None => s.lists.iter().min_by_key(|l| l.1.place).map(|l| l.0.clone()),
            };
            Ok(vec![What::AddTask { list: list.ok_or(No("no_list", "The lists of tasks are not here yet."))?, id: id.clone(), title: task_name(title)?, due, before: Vec::new() }])
        })?;
        Ok(id)
    }
    pub fn set_task(&self, list: &str, id: &str, done: Option<bool>, title: Option<&str>, due: Option<Due>) -> Result<(), No> {
        self.change(|s| {
            let id = &*s.task_id(id).to_string();
            let t = s.tasks().into_iter().find(|t| (t.list.as_str(), t.id.as_str()) == (list, id)).ok_or(NOT_THERE)?;
            if done == Some(true) && s.sight == Sight::Panel {
                s.ticked.insert(id.into(), (list.into(), t.task));
            }
            Ok(vec![What::SetTask { list: list.into(), id: id.into(), done, title: title.map(task_name).transpose()?, due, updated: String::new() }])
        })
    }
    pub fn delete_task(&self, list: &str, id: &str) -> Result<(), No> {
        self.change(|s| {
            let id = &*s.task_id(id).to_string();
            s.tasks().iter().find(|t| (t.list.as_str(), t.id.as_str()) == (list, id)).ok_or(NOT_THERE)?;
            s.ticked.remove(id);
            Ok(vec![What::DeleteTask { list: list.into(), id: id.into() }])
        })
    }

    pub fn add_event(&self, calendar: Option<&str>, title: &str, start: Moment, end: Option<Moment>) -> Result<String, No> {
        // The letters that Google allows are those of base32hex, and hexadecimal digits are among them.
        let id = new_id()?;
        self.change(|s| {
            let found = match calendar {
                Some(c) => s.calendars.get_key_value(c),
                None => s.calendars.iter().find(|c| c.1.primary),
            };
            let (calendar, c) = found.ok_or(NO_CALENDAR)?;
            if !c.writable {
                return Err(READ_ONLY);
            }
            let end = end.unwrap_or(match start {
                Moment::At(t) => Moment::At(t + HOUR),
                Moment::Day(d) => Moment::Day(d + 1),
            });
            Ok(vec![What::AddEvent { calendar: calendar.clone(), id: id.clone(), title: name(title)?, start, end: ends(start, end)? }])
        })?;
        Ok(id)
    }
    /// A new start alone moves the event and keeps its length.
    pub fn set_event(&self, calendar: &str, id: &str, title: Option<&str>, start: Option<Moment>, end: Option<Moment>) -> Result<(), No> {
        let zone = self.world.zone;
        self.change(|s| {
            let e = own_event(s, calendar, id, zone)?;
            let time = match (start, end) {
                (None, None) => None,
                (Some(s), None) => Some((
                    s,
                    match (s, e.start, e.end) {
                        (Moment::At(n), Moment::At(a), Moment::At(b)) => Moment::At(n + b.saturating_sub(a)),
                        (Moment::Day(n), Moment::Day(a), Moment::Day(b)) => Moment::Day(n + b - a),
                        (Moment::At(n), ..) => Moment::At(n + HOUR),
                        (Moment::Day(n), ..) => Moment::Day(n + 1),
                    },
                )),
                (s, Some(end)) => {
                    let start = s.unwrap_or(e.start);
                    Some((start, ends(start, end)?))
                }
            };
            let seen = Seen { title: e.title, start: e.start, end: e.end };
            Ok(vec![What::SetEvent { calendar: calendar.into(), id: id.into(), etag: e.etag, seen, title: title.map(name).transpose()?, time }])
        })
    }
    pub fn delete_event(&self, calendar: &str, id: &str) -> Result<(), No> {
        let zone = self.world.zone;
        self.change(|s| {
            let e = own_event(s, calendar, id, zone)?;
            let seen = Seen { title: e.title, start: e.start, end: e.end };
            Ok(vec![What::DeleteEvent { calendar: calendar.into(), id: id.into(), etag: e.etag, seen }])
        })
    }

    // --- other days ---

    /// What is on these days, which begin with `from` and end before `until`. It may ask Google, so it needs a thread of its own.
    pub fn look_days(&self, from: &str, until: &str) -> Result<Value, No> {
        let zone = self.world.zone;
        let range = read_day(from).zip(read_day(until)).filter(|(a, b)| (1..=MOST_DAYS).contains(&(b - a)));
        let (from, until) = range.ok_or(No("bad_input", "It needs two days like 2026-12-27, the second later, by 62 days at most."))?;
        let answer = |s: &State| serde_json::to_value(days::days(s, from, until, zone)).map_err(|_| No("internal", "The days could not be written."));
        // One after the other, so that the same days are not asked for twice.
        let _one = lock(&self.looking);
        let calendars = {
            let s = lock(&self.state);
            if s.phase != Phase::In {
                return Err(NOT_IN);
            }
            if !s.allows(Part::Calendar) {
                return Err(NOT_ALLOWED);
            }
            if s.knows(from, until, self.now()) {
                return answer(&s);
            }
            if s.pace(Part::Calendar).hold > self.now() {
                return Err(NO_ANSWER);
            }
            if s.calendars.is_empty() {
                return Err(NO_CALENDAR);
            }
            s.calendars.clone()
        };
        let session = self.session().ok_or(NO_ANSWER)?;
        let found = calendar::look(&self.api(&session), &calendars, from, until, zone);
        let mut s = self.still(&session).ok_or(NOT_IN)?;
        match found {
            Ok(found) => {
                s.keep_look(Looked { from, until, at: session.now, found }, zone);
                answer(&s)
            }
            Err(f) => {
                if !self.all_over(&mut s, &f) && matches!(f, Fail::Wait(_)) {
                    s.paces[index(Part::Calendar)].failed(&f, session.now, (self.world.chance)());
                }
                self.publish(&s);
                Err(NO_ANSWER)
            }
        }
    }

    /// Takes a notice away and changes nothing at Google.
    pub fn hide(&self, id: &str) -> Result<(), No> {
        let (now, zone) = (self.now(), self.world.zone);
        let mut s = lock(&self.state);
        let before = s.kept.clone();
        s.said.remove(id);
        if let Some(mail) = id.strip_prefix("mail-") {
            s.kept.noticed.retain(|m| m != mail);
        } else if let Some((id, t, _)) = s.reminders(now, zone).into_iter().find(|r| r.0 == id) {
            s.kept.dismissed.insert(id, t);
        }
        // It would come back after a restart otherwise.
        if s.kept != before && self.save(&s).is_err() {
            s.kept = before;
            return Err(NOT_WRITTEN);
        }
        self.publish(&s);
        Ok(())
    }

    pub fn open(&self, url: Option<String>) -> Result<(), No> {
        let url = url.filter(|u| sign::is_google(u)).ok_or(NOT_THERE)?;
        (self.world.open)(&url).map_err(|_| No("browser", "The browser could not be opened."))
    }

    // --- the inbox and an open mail ---

    /// Shows more of the inbox.
    pub fn older(&self) -> Result<(), No> {
        let mut s = lock(&self.state);
        if s.phase != Phase::In {
            return Err(NOT_IN);
        }
        // What was asked for before has to come first.
        if s.inbox.asked >= s.want {
            s.want = (s.want + mail::SHOWN).min(mail::MOST_SHOWN);
        }
        s.paces[index(Part::Mail)].last = 0;
        self.publish(&s);
        drop(s);
        (self.world.wake)();
        Ok(())
    }

    /// Opens a conversation in the panel. This only says so; [`Engine::read_letter`] brings the text and needs a thread of its own.
    pub fn open_letter(&self, id: &str) -> Result<(), No> {
        let mut s = lock(&self.state);
        if s.phase != Phase::In {
            return Err(NOT_IN);
        }
        if !s.allows(Part::Mail) {
            return Err(NOT_ALLOWED);
        }
        let known = s.thread_of(id);
        let (sure, thread) = (known.is_some(), known.unwrap_or_else(|| id.into()));
        // The second click of two.
        if s.letter.as_ref().is_some_and(|l| l.thread == thread && !matches!(l.stage, letter::Stage::Failed(_))) {
            return Ok(());
        }
        let title = s.all_mails().filter(|m| m.thread == thread).max_by_key(|m| m.time).map(|m| m.subject.clone());
        s.letters += 1;
        s.letter = Some(Letter::new(s.letters, thread, sure, title));
        self.publish(&s);
        Ok(())
    }

    /// Asks Gmail for the conversation that was opened, if nobody does so already, and marks it as read. It does not wait for a
    /// turn that is under way.
    pub fn read_letter(&self) {
        let (session, n, thread, sure) = {
            let mut state = lock(&self.state);
            let s = &mut *state;
            let now = self.now();
            let wait = s.pace(Part::Mail).wait;
            let Some(l) = s.letter.as_mut().filter(|l| l.stage == letter::Stage::Loading && !l.taken) else { return };
            l.taken = true;
            let no = if !s.line { Some(Fail::Unreachable) } else { (wait > now).then_some(Fail::Wait(0)) };
            if let Some(f) = no {
                l.stage = letter::Stage::Failed(letter::why(&f));
                return self.publish(s);
            }
            let (n, thread, sure) = (l.n, l.thread.clone(), l.sure);
            let Some(auth) = s.auth.clone() else { return };
            (Session { auth, age: s.age, allowed: s.allowed(), now }, n, thread, sure)
        };
        let result = letter::fetch(&self.api(&session), &thread, sure);
        let unread = {
            let Some(mut state) = self.still(&session) else { return };
            let s = &mut *state;
            if let Err(f) = &result {
                if !self.all_over(s, f) && matches!(f, Fail::Wait(_) | Fail::NotAllowed | Fail::NotOn) {
                    s.paces[index(Part::Mail)].failed(f, session.now, (self.world.chance)());
                }
            }
            // Something else may be open by now, or nothing.
            if let Some(l) = s.letter.as_mut().filter(|l| l.n == n) {
                match result {
                    Ok(v) if l.fill(&v) => {}
                    Ok(_) => l.stage = letter::Stage::Failed(letter::why(&Fail::Missing)),
                    Err(f) => l.stage = letter::Stage::Failed(letter::why(&f)),
                }
            }
            self.publish(s);
            s.letter.as_ref().filter(|l| l.n == n && l.pages.iter().any(|p| s.is_unread(&p.mail))).map(|l| l.thread.clone())
        };
        if let Some(thread) = unread {
            // If it cannot be written down, the mail stays unread. That is all.
            let _ = self.read_talk(&thread);
        }
    }

    /// Unfolds a mail of the open conversation, or folds it.
    pub fn unfold(&self, id: &str) -> Result<(), No> {
        let mut s = lock(&self.state);
        let l = s.letter.as_mut().filter(|l| l.pages.iter().any(|p| p.mail.id == id)).ok_or(NOT_THERE)?;
        match l.open.iter().position(|o| o == id) {
            Some(i) => drop(l.open.remove(i)),
            None => l.open.push(id.into()),
        }
        self.publish(&s);
        Ok(())
    }

    /// The HTML of an open mail, or a picture in it, in pieces. It may ask Google or the web, so it needs a thread of its own.
    /// Once `gone` says that nobody wants it any more, nothing else is asked for.
    pub fn read_page(&self, id: &str, ask: &PageAsk, gone: &dyn Fn() -> bool) -> Result<Value, No> {
        let from = usize::try_from(ask.from).map_err(|_| NO_PLACE)?;
        match &ask.part {
            None => self.page_text(id, from, gone),
            Some(part) => self.page_picture(id, part, from, gone),
        }
    }

    fn page_text(&self, id: &str, from: usize, gone: &dyn Fn() -> bool) -> Result<Value, No> {
        let piece = |s: &sheet::Sheet| s.piece(from).ok_or(NO_PLACE).and_then(written);
        // The piece, or the names of what is still missing for it.
        type Found = (u64, Arc<AtomicBool>, Result<Value, Vec<String>>);
        let look = |n: Option<u64>| -> Result<Found, No> {
            let mut s = lock(&self.state);
            let (n, stop, page) = open_page(&mut s, n, id)?;
            let sheet = page.sheet.as_ref().ok_or(NOT_THERE)?;
            Ok((n, stop, if sheet.is_whole() { Ok(piece(sheet)?) } else { Err(sheet.apart()) }))
        };
        let (n, stop, found) = look(None)?;
        if let Ok(v) = found {
            return Ok(v);
        }
        let over = || gone() || stop.load(Ordering::SeqCst);
        let _line = self.lines.take(format!("{n} {id}"), &over).ok_or(NOT_OPEN)?;
        // Somebody else may have brought it in the meantime.
        let apart = match look(Some(n))?.2 {
            Ok(v) => return Ok(v),
            Err(apart) => apart,
        };
        let got = self.attachments(id, &apart, &over)?;
        let mut s = lock(&self.state);
        open_page(&mut s, Some(n), id)?.2.fill(got);
        self.publish(&s);
        piece(open_page(&mut s, Some(n), id)?.2.sheet.as_ref().ok_or(NOT_THERE)?)
    }

    fn page_picture(&self, id: &str, part: &str, from: usize, gone: &dyn Fn() -> bool) -> Result<Value, No> {
        let answer = |bytes: &[u8]| match crate::pictures::kind(bytes) {
            Some(_) if bytes.len() <= mantel_protocol::page::MAX_PAGE_PICTURE => sheet::picture(bytes, from).ok_or(NO_PLACE).and_then(written),
            _ => Err(NO_PICTURE),
        };
        let look = |n: Option<u64>| -> Result<(u64, Arc<AtomicBool>, String, Place), No> {
            let mut s = lock(&self.state);
            let on = s.pictures_on(id);
            let (n, stop, page) = open_page(&mut s, n, id)?;
            let (key, place) = page.sheet.as_ref().and_then(|s| s.find(part)).ok_or(NOT_THERE)?;
            if key.starts_with("https:") && !on {
                return Err(PICTURES_OFF);
            }
            Ok((n, stop, key, place))
        };
        let (n, stop, key, place) = look(None)?;
        let lines = match place {
            Place::Here(b) => return answer(&b),
            Place::Apart(_) => &self.lines,
            Place::Web => &self.web_lines,
        };
        let over = || gone() || stop.load(Ordering::SeqCst);
        let _line = lines.take(format!("{n} {id} {key}"), &over).ok_or(NOT_OPEN)?;
        // Somebody else may have brought it in the meantime.
        let bytes = match look(Some(n))?.3 {
            Place::Here(b) => return answer(&b),
            Place::Apart(a) => self.attachments(id, &[a], &over)?.pop().unwrap_or_default(),
            Place::Web => (self.world.picture)(&key, &over).map_err(|_| NO_PICTURE)?.bytes,
        };
        let bytes = {
            let mut s = lock(&self.state);
            let sheet = open_page(&mut s, Some(n), id)?.2.sheet.as_mut().ok_or(NOT_THERE)?;
            sheet.keep(key, bytes).ok_or(NO_PICTURE)?
        };
        answer(&bytes)
    }

    /// What Gmail keeps apart from a mail, one after the other. It needs a line.
    fn attachments(&self, mail: &str, ids: &[String], over: &dyn Fn() -> bool) -> Result<Vec<Vec<u8>>, No> {
        let session = self.session().filter(|n| self.with(|s| s.pace(Part::Mail).wait) <= n.now).ok_or(NO_ANSWER)?;
        let api = self.api(&session);
        let get = |id: &String| {
            let v = api.get(&mail::attachment_url(&api.places.mail, mail, id))?;
            v["data"].as_str().map(letter::unbase64).ok_or(Fail::Odd)
        };
        let failed = |f: Fail| {
            if let Some(mut s) = self.still(&session) {
                if !self.all_over(&mut s, &f) && matches!(f, Fail::Wait(_) | Fail::NotAllowed | Fail::NotOn) {
                    s.paces[index(Part::Mail)].failed(&f, session.now, (self.world.chance)());
                }
                self.publish(&s);
            }
            if matches!(f, Fail::Missing | Fail::Gone) {
                NOT_THERE
            } else {
                NO_ANSWER
            }
        };
        ids.iter().map(|id| if over() { Err(NOT_OPEN) } else { get(id).map_err(failed) }).collect()
    }

    /// The setting. It counts for the mail that is open, too.
    pub fn load_pictures(&self, yes: bool) {
        let mut s = lock(&self.state);
        if std::mem::replace(&mut s.pictures, yes) != yes {
            self.publish(&s);
        }
    }
    /// Shows the pictures from the web in this mail, until it is closed.
    pub fn show_pictures(&self, id: &str) -> Result<(), No> {
        let mut s = lock(&self.state);
        open_page(&mut s, None, id)?.2.sheet.as_mut().filter(|s| s.has_web()).ok_or(NOT_THERE)?.on = true;
        self.publish(&s);
        Ok(())
    }
    /// The same from now on for all mails of its sender, or no more. Then this one stays as it is until it is closed.
    pub fn always_pictures(&self, id: &str, yes: bool) -> Result<(), No> {
        let mut s = lock(&self.state);
        let on = yes || s.pictures_on(id);
        let page = open_page(&mut s, None, id)?.2;
        let sender = letter::sender(&page.mail).ok_or(No("no_sender", "The mail does not say who sent it."))?;
        let before = s.kept.senders.clone();
        s.kept.senders.retain(|a| *a != sender);
        if yes {
            s.kept.senders.push(sender);
            let more = s.kept.senders.len().saturating_sub(SENDERS);
            s.kept.senders.drain(..more);
        }
        if s.kept.senders != before && self.save(&s).is_err() {
            s.kept.senders = before;
            return Err(NOT_WRITTEN);
        }
        open_page(&mut s, None, id)?.2.sheet.iter_mut().for_each(|s| s.on = on);
        self.publish(&s);
        Ok(())
    }

    /// Back to the inbox.
    pub fn close_letter(&self) {
        let mut s = lock(&self.state);
        if s.letter.take().is_some() {
            self.publish(&s);
        }
    }
    /// The same, if it is this conversation that is open.
    fn leave(&self, thread: &str) {
        if self.with(|s| s.letter.as_ref().is_some_and(|l| l.thread == thread)) {
            self.close_letter();
        }
    }

    /// As a click in a conversation does it: then that is over.
    pub fn mark_unread(&self, id: &str) -> Result<(), No> {
        self.read_mail(id, false)?;
        if let Some(thread) = self.with(|s| s.thread_of(id)) {
            self.leave(&thread);
        }
        Ok(())
    }

    /// Opens the page of Google where the parts that are not on in the project can be switched on.
    pub fn switch_on(&self) -> Result<(), No> {
        let off: Vec<&str> = self.with(|s| {
            let off = PARTS.into_iter().filter(|p| s.allows(*p) && s.pace(*p).trouble == Some(Trouble::NotOn));
            off.map(|p| ["calendar-json.googleapis.com", "tasks.googleapis.com", "gmail.googleapis.com"][index(p)]).collect()
        });
        if off.is_empty() {
            return Err(NOT_THERE);
        }
        self.open(Some(format!("https://console.cloud.google.com/flows/enableapi?apiid={}", off.join(","))))?;
        lock(&self.state).switching = self.now() + 5 * MINUTE;
        (self.world.wake)();
        Ok(())
    }

    // --- the turns ---

    fn session(&self) -> Option<Session> {
        let now = self.now();
        let s = lock(&self.state);
        let auth = s.auth.clone().filter(|_| s.phase == Phase::In && s.way(now))?;
        Some(Session { auth, age: s.age, allowed: s.allowed(), now })
    }
    fn api<'a>(&'a self, session: &'a Session) -> Api<'a> {
        Api { web: &*self.world.web, places: &self.world.places, auth: &session.auth, now: session.now }
    }
    /// The state, if it is still that of the session.
    fn still(&self, session: &Session) -> Option<std::sync::MutexGuard<'_, State>> {
        Some(lock(&self.state)).filter(|s| s.age == session.age)
    }

    /// What a failure means for everything. True if it was only that.
    fn all_over(&self, s: &mut State, f: &Fail) -> bool {
        match f {
            Fail::Unreachable => {
                s.unreachable += 1;
                s.again = self.now() + pause(s.unreachable + 2, (self.world.chance)());
            }
            Fail::SignedOut => self.end(s, Phase::Expired),
            Fail::BadClient => self.end(s, Phase::BadClient),
            _ => {
                (s.unreachable, s.again) = (0, 0);
                return false;
            }
        }
        true
    }

    /// Does what is due and says when to come again. None: not before something happens.
    pub fn turn(&self) -> Option<u64> {
        let _one = lock(&self.turn);
        if self.whose() {
            self.send_changes();
            PARTS.into_iter().for_each(|p| self.look(p));
            // Some had to wait until the tasks were here.
            self.send_changes();
        }
        let mut s = lock(&self.state);
        self.keep_token(&mut s);
        let shown = self.show(&mut s);
        s.next(self.now()).into_iter().chain(shown).min()
    }

    /// Brings out the reminders whose time has come, and says when to come again. It asks nobody, so it needs a thread of its
    /// own: a turn can take minutes when no answers come.
    pub fn tick(&self) -> Option<u64> {
        self.show(&mut lock(&self.state))
    }

    fn show(&self, s: &mut State) -> Option<u64> {
        let (now, zone) = (self.now(), self.world.zone);
        let before = s.kept.clone();
        s.tidy(now, zone);
        if s.kept != before {
            // If it fails, a notice comes back after a restart. Nothing worse.
            let _ = self.save(s);
        }
        self.publish(s);
        s.next_shown(now, zone)
    }

    /// Google may hand out another token for the time after this hour.
    fn keep_token(&self, s: &mut State) {
        let new = s.auth.as_ref().map(|a| lock(&a.refresh).clone());
        if let (Some(new), Some(a)) = (new, &mut s.account) {
            if a.refresh != new {
                a.refresh = new;
                let _ = self.folder.write(File::Account, a);
            }
        }
    }

    /// After a sign-in: is it still the same person? What was kept for another one must not be sent.
    fn whose(&self) -> bool {
        let Some(session) = self.session() else { return false };
        let hold = {
            let s = lock(&self.state);
            if s.kept.sure {
                return true;
            }
            s.askable()
        };
        if hold > session.now {
            return false;
        }
        let (api, a) = (self.api(&session), session.allowed);
        let mut found = Ok(None);
        for (yes, url, field) in [(a.mail, format!("{}/users/me/profile", api.places.mail), "emailAddress"), (a.calendars, format!("{}/users/me/calendarList/primary", api.places.calendar), "id")] {
            if yes {
                found = api.get(&url).map(|v| v[field].as_str().map(String::from));
                if !matches!(found, Err(Fail::NotAllowed | Fail::NotOn | Fail::Missing | Fail::Refused(..))) {
                    break;
                }
            }
        }
        let Some(mut s) = self.still(&session) else { return false };
        let owner = match found {
            Err(f @ (Fail::Unreachable | Fail::SignedOut | Fail::BadClient | Fail::Wait(_) | Fail::Server | Fail::Lost | Fail::Odd)) => {
                if !self.all_over(&mut s, &f) {
                    let chance = (self.world.chance)();
                    s.paces.iter_mut().for_each(|p| p.failed(&f, session.now, chance));
                }
                return false;
            }
            // Nobody can say. Then nothing old counts.
            Err(_) => None,
            Ok(o) => o,
        };
        if owner.is_none() || (s.kept.owner.is_some() && s.kept.owner != owner) {
            s.kept = Kept::default();
            s.inbox = Inbox::default();
        }
        s.kept.owner = owner;
        s.kept.sure = true;
        let _ = self.save(&s);
        true
    }

    fn look(&self, part: Part) {
        let Some(session) = self.session() else { return };
        let now = session.now;
        let (mut calendars, mut lists, mut inbox, relist, want) = {
            let s = lock(&self.state);
            if !allows(session.allowed, part) || s.due(part, now) > now || s.blocked(part) {
                return;
            }
            // Which calendars there are changes rarely, so not every time.
            let ok = s.pace(part).ok;
            (s.calendars.clone(), s.lists.clone(), s.inbox.clone(), s.pace(part).last == 0 || now / HOUR != ok / HOUR, s.want)
        };
        let api = self.api(&session);
        let result = match part {
            Part::Calendar => calendar::sync(&api, &mut calendars, relist, session.allowed.calendars, self.world.zone).map(|()| Vec::new()),
            Part::Tasks => tasks::sync(&api, &mut lists).map(|()| Vec::new()),
            Part::Mail => mail::sync(&api, &mut inbox, want),
        };
        let Some(mut s) = self.still(&session) else { return };
        // Each calendar and list is whole in itself, so also after a failure what came before it counts.
        (s.calendars, s.lists, s.inbox) = (calendars, lists, inbox);
        match result {
            Ok(new) => {
                let before = s.pace(part).ok;
                // With nothing switched on nobody could say whose it is. The tasks never can. Not only after a "not on": another
                // failure in between would hide that.
                let tells = part == Part::Mail || (part == Part::Calendar && session.allowed.calendars);
                if tells && (before == 0 || s.pace(part).trouble == Some(Trouble::NotOn)) && s.kept.owner.is_none() {
                    s.kept.sure = false;
                }
                (s.unreachable, s.again) = (0, 0);
                s.paces[index(part)].went_well(now, (self.world.chance)());
                if part == Part::Mail {
                    self.new_mail(&mut s, new, before, now);
                    if want < s.want {
                        // "Older" was clicked in the meantime.
                        s.paces[index(part)].last = 0;
                    }
                }
            }
            Err(f) => {
                if !self.all_over(&mut s, &f) {
                    s.paces[index(part)].failed(&f, now, (self.world.chance)());
                }
            }
        }
        drop(s);
        if part == Part::Calendar {
            (self.world.wound)();
        }
    }

    fn new_mail(&self, s: &mut State, new: Vec<String>, before: u64, now: u64) {
        // Only what has just come may come out as a card. After a start or a long pause it is old already.
        let fresh = before > 0 && now.saturating_sub(before) <= 20 * MINUTE;
        for id in new {
            let Some(time) = s.inbox.mails.iter().find(|m| m.id == id).map(|m| m.time) else { continue };
            if fresh && time + 2 * MINUTE >= before {
                s.cards.insert(mail_notice(&id), time);
            }
            if !s.kept.noticed.contains(&id) {
                s.kept.noticed.push(id);
            }
        }
        (s.kept.history, s.kept.newest) = (s.inbox.history.clone(), s.inbox.newest);
        let _ = self.save(s);
    }

    fn send_changes(&self) {
        while let Some(session) = self.session() {
            if !self.send_one(&session) {
                return;
            }
        }
    }

    /// False: there is none to send now.
    fn send_one(&self, session: &Session) -> bool {
        let now = session.now;
        let (n, stage, mut what) = {
            let Some(mut s) = self.still(session) else { return true };
            let due = |s: &State, i: usize| {
                let c = &s.kept.changes[i];
                let p = c.what.part();
                c.after.max(s.pace(p).hold) <= now && s.first(i) && allows(session.allowed, p) && s.ready(c)
            };
            let Some(i) = (0..s.kept.changes.len()).find(|i| due(&s, *i)) else { return false };
            let Change { n, stage, what, .. } = s.kept.changes[i].clone();
            if matches!(&what, What::AddTask { list, .. } if stage == Stage::Waiting && !s.lists.contains_key(list)) {
                self.give_up(&mut s, i, "The list is not there any more.");
                return true;
            }
            (n, stage, what)
        };
        let api = self.api(session);
        let result = if stage == Stage::Sent {
            outbox::look(&api, &what)
        } else {
            let asked = what.clone();
            let ready = outbox::prepare(&api, &mut what);
            {
                let Some(mut s) = self.still(session) else { return true };
                let Some(i) = s.kept.changes.iter().position(|c| c.n == n) else { return true };
                // The person has changed it once more while Google was asked. Then it starts anew.
                if s.kept.changes[i].what != asked {
                    return true;
                }
                if ready == Ok(None) {
                    // Before it goes out, or nobody would know after a crash.
                    (s.kept.changes[i].what, s.kept.changes[i].stage) = (what.clone(), Stage::Sent);
                    if self.save(&s).is_err() {
                        let c = &mut s.kept.changes[i];
                        (c.stage, c.after) = (Stage::Waiting, now + MINUTE);
                        return true;
                    }
                }
            }
            match ready {
                Ok(None) => outbox::send(&api, &what),
                Ok(Some(done)) => Ok(done),
                Err(f) => Err(f),
            }
        };
        let Some(mut s) = self.still(session) else { return true };
        let Some(i) = s.kept.changes.iter().position(|c| c.n == n) else { return true };
        match result {
            Ok(Done::Yes(v)) => self.settle(&mut s, i, &v),
            Ok(Done::Undone(v)) => {
                s.paces[index(what.part())].last = 0;
                self.settle(&mut s, i, &v);
            }
            Ok(Done::Gone) => match what {
                What::DeleteTask { .. } | What::DeleteEvent { .. } | What::Read { .. } | What::Archive { .. } => self.settle(&mut s, i, &Value::Null),
                _ => {
                    self.settle(&mut s, i, &Value::Null);
                    s.say("Not changed", about(&what, "It was deleted in the meantime."), now);
                }
            },
            Ok(Done::NotYet(version)) => {
                let c = &mut s.kept.changes[i];
                (c.stage, c.tries) = (Stage::Waiting, c.tries + 1);
                if let (Some(v), What::SetEvent { etag, .. } | What::DeleteEvent { etag, .. }) = (version, &mut c.what) {
                    *etag = v;
                }
                if c.tries >= MOST_TRIES {
                    self.give_up(&mut s, i, "Google did not take it.");
                }
            }
            Ok(Done::Kept(why)) => {
                s.paces[index(what.part())].last = 0;
                self.give_up(&mut s, i, why);
            }
            Err(f) => {
                // Surely not done, if it was only now that it should be.
                if stage == Stage::Waiting && !unclear(&f) {
                    s.kept.changes[i].stage = Stage::Waiting;
                }
                match f {
                    _ if self.all_over(&mut s, &f) => {}
                    Fail::Lost | Fail::Server | Fail::Odd => {
                        let c = &mut s.kept.changes[i];
                        c.fails += 1;
                        // It may still be on its way, so not at once.
                        c.after = now + pause(c.fails, (self.world.chance)()).max(5000);
                    }
                    Fail::Wait(_) | Fail::NotAllowed | Fail::NotOn => s.paces[index(what.part())].failed(&f, now, (self.world.chance)()),
                    _ => self.give_up(&mut s, i, "Google refused it."),
                }
            }
        }
        // If this fails, the change is looked up once more after a restart, which does no harm.
        let _ = self.save(&s);
        true
    }

    fn give_up(&self, s: &mut State, i: usize, why: &str) {
        let c = s.kept.changes.remove(i);
        // What builds on it cannot be done either.
        if matches!(c.what, What::AddTask { .. } | What::AddEvent { .. }) {
            s.kept.changes.retain(|o| o.what.id() != c.what.id());
        }
        s.say("Not changed", about(&c.what, why), self.now());
    }

    /// It is done. What Google has said about it counts at once, not only after the next look.
    fn settle(&self, s: &mut State, i: usize, v: &Value) {
        let zone = self.world.zone;
        let what = s.kept.changes.remove(i).what;
        let old = what.id().to_string();
        match &what {
            What::Read { id, read, .. } => {
                s.inbox.read(id, *read);
                s.letter.iter_mut().flat_map(|l| &mut l.pages).filter(|p| p.mail.id == *id).for_each(|p| p.mail.unread = !read);
                if !read {
                    // It belongs into the list of the unread ones again, and only Gmail knows how it looks.
                    s.paces[index(Part::Mail)].last = 0;
                }
            }
            What::Archive { thread, until, .. } => s.inbox.archive(thread, *until),
            What::AddTask { list, .. } | What::SetTask { list, .. } if !v.is_null() => {
                s.lists.entry(list.clone()).or_default().put(v);
            }
            What::AddTask { list, id, .. } | What::SetTask { list, id, .. } | What::DeleteTask { list, id } => {
                s.lists.get_mut(list).map(|l| l.tasks.remove(id));
                s.ticked.remove(id);
            }
            What::AddEvent { calendar, .. } | What::SetEvent { calendar, .. } if !v.is_null() => {
                s.calendars.get_mut(calendar).iter_mut().for_each(|c| c.put(v, zone));
            }
            What::AddEvent { calendar, id, .. } | What::SetEvent { calendar, id, .. } | What::DeleteEvent { calendar, id, .. } => {
                s.calendars.get_mut(calendar).map(|c| c.events.remove(id));
            }
        }
        if let What::AddEvent { calendar, id, .. } | What::SetEvent { calendar, id, .. } | What::DeleteEvent { calendar, id, .. } = &what {
            s.put_looked(calendar, id, v, zone);
        }
        let (new, version) = (v["id"].as_str().unwrap_or(&old), v["etag"].as_str());
        if matches!(what, What::AddTask { .. }) && new != old {
            s.firsts.insert(new.into(), old.clone());
        }
        if let Some(t) = s.ticked.remove(&old) {
            s.ticked.insert(new.into(), t);
        }
        s.kept.changes.iter_mut().filter(|c| c.what.part() == what.part()).for_each(|c| c.what.follow(&old, new, version));
        // What was still to follow would be sent for this version, and by now that is one with guests.
        if what.part() == Part::Calendar && calendar::read(v).is_some_and(|e| e.guests) {
            while let Some(i) = s.kept.changes.iter().position(|c| (c.what.part(), c.what.id()) == (Part::Calendar, &old)) {
                self.give_up(s, i, GUESTS);
            }
        }
    }
}

/// A mail of the open conversation, which one that is, and what stops the pictures on their way. With `n` only if it is still that one.
fn open_page<'a>(s: &'a mut State, n: Option<u64>, id: &str) -> Result<(u64, Arc<AtomicBool>, &'a mut letter::Page), No> {
    let l = s.letter.as_mut().filter(|l| n.is_none_or(|n| l.n == n)).ok_or(NOT_OPEN)?;
    let page = l.pages.iter_mut().find(|p| p.mail.id == id).ok_or(NOT_OPEN)?;
    Ok((l.n, l.stop.0.clone(), page))
}
fn written(v: impl Serialize) -> Result<Value, No> {
    serde_json::to_value(v).map_err(|_| No("internal", "The page could not be written."))
}

const READ_ONLY: No = No("read_only", "This calendar cannot be changed from here.");

fn about(what: &What, why: &str) -> String {
    match what.title() {
        Some(t) => format!("{}\n{why}", plain(t, 200)),
        None => why.into(),
    }
}
fn new_id() -> Result<String, No> {
    Ok(random::<16>().map_err(|_| No("internal", "Windows gave no random number."))?.iter().map(|b| format!("{b:02x}")).collect())
}
fn name(title: &str) -> Result<String, No> {
    name_of(title, 200)
}
fn task_name(title: &str) -> Result<String, No> {
    name_of(title, tasks::LONGEST)
}
fn name_of(title: &str, most: usize) -> Result<String, No> {
    Some(plain(title, most)).filter(|t| !t.is_empty()).ok_or(No("bad_input", "It needs a title."))
}
fn ends(start: Moment, end: Moment) -> Result<Moment, No> {
    let fine = match (start, end) {
        (Moment::At(a), Moment::At(b)) => a <= b,
        (Moment::Day(a), Moment::Day(b)) => a < b,
        _ => false,
    };
    fine.then_some(end).ok_or(No("bad_input", "It has to end after it starts, and both have a time or neither."))
}
/// One that can be changed without anybody else hearing of it.
fn own_event(s: &State, calendar: &str, id: &str, zone: Zone) -> Result<Event, No> {
    let a = s.everything(zone).into_iter().find(|a| (a.calendar.as_str(), a.event.id.as_str()) == (calendar, id)).ok_or(NOT_THERE)?;
    if !a.writable {
        return Err(READ_ONLY);
    }
    if a.event.guests {
        return Err(No("guests", "Others are invited. Change it in Google Calendar."));
    }
    Ok(a.event)
}

/// For whoever has to say it in a call.
pub fn refused(r: Refusal) -> mantel_protocol::Outcome {
    mantel_protocol::Outcome::failed(r.code(), r.text())
}
