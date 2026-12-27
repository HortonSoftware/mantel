//! Changes made here, on their way to Google. Each is written down before anybody hears of it and once more before it is
//! sent. So whatever happens to the answer or to this program, it is known that a change may have been made, and then
//! Google is asked how things are before anything is sent again.

use crate::api::{Api, Fail};
use crate::calendar::{self, event_url, events_url, write_moment};
use crate::http::Method;
use crate::mail::{self, labels, message_url};
use crate::tasks::{self, task_url, tasks_url, write_due};
use crate::when::Moment;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Calendar,
    Tasks,
    Mail,
}
pub const PARTS: [Part; 3] = [Part::Calendar, Part::Tasks, Part::Mail];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum What {
    Read {
        id: String,
        read: bool,
        /// How far the history of Gmail went before it was sent.
        #[serde(default)]
        since: String,
    },
    /// The conversation as the person has seen it. The button in Gmail takes the whole one, but a reply that has come since
    /// would then leave the inbox unseen.
    Archive {
        id: String,
        thread: String,
        /// The time of the newest mail of it that was shown.
        until: u64,
        /// When the button was clicked. What was read by then has been seen as well.
        at: u64,
        /// The mails that it comes to, and as above.
        #[serde(default)]
        ids: Vec<String>,
        #[serde(default)]
        since: String,
    },
    AddTask {
        list: String,
        /// Ours, until Google gives one.
        id: String,
        title: String,
        due: Option<i64>,
        /// Tasks of the same name that were there before, so that ours can be found if the answer is lost.
        #[serde(default)]
        before: Vec<String>,
    },
    SetTask {
        list: String,
        id: String,
        done: Option<bool>,
        title: Option<String>,
        due: Option<Due>,
        /// When the task was last changed before this was sent, as Google wrote it.
        #[serde(default)]
        updated: String,
    },
    DeleteTask {
        list: String,
        id: String,
    },
    AddEvent {
        calendar: String,
        /// Chosen here, which Google allows. So a second try cannot make a second event.
        id: String,
        title: String,
        start: Moment,
        end: Moment,
    },
    SetEvent {
        calendar: String,
        id: String,
        etag: String,
        /// What the person saw when they changed it.
        seen: Seen,
        title: Option<String>,
        time: Option<(Moment, Moment)>,
    },
    DeleteEvent {
        calendar: String,
        id: String,
        etag: String,
        seen: Seen,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Due {
    On(i64),
    /// The date is taken away.
    Never,
}
impl Due {
    pub fn day(self) -> Option<i64> {
        match self {
            Due::On(d) => Some(d),
            Due::Never => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Seen {
    pub title: String,
    pub start: Moment,
    pub end: Moment,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// Surely not done.
    Waiting,
    /// It may have been done.
    Sent,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub n: u64,
    #[serde(flatten)]
    pub what: What,
    pub stage: Stage,
    /// How often it was sent and turned out not to have been done.
    #[serde(default)]
    pub tries: u32,
    /// Failures in a row, for the length of the pause.
    #[serde(skip)]
    pub fails: u32,
    /// Not before this.
    #[serde(skip)]
    pub after: u64,
}

/// Sent so often without effect, a change is given up.
pub const MOST_TRIES: u32 = 5;

impl What {
    pub fn part(&self) -> Part {
        match self {
            What::Read { .. } | What::Archive { .. } => Part::Mail,
            What::AddTask { .. } | What::SetTask { .. } | What::DeleteTask { .. } => Part::Tasks,
            _ => Part::Calendar,
        }
    }
    /// What it is about. Changes of the same thing go one after the other.
    pub fn id(&self) -> &str {
        match self {
            What::Read { id, .. }
            | What::Archive { id, .. }
            | What::AddTask { id, .. }
            | What::SetTask { id, .. }
            | What::DeleteTask { id, .. }
            | What::AddEvent { id, .. }
            | What::SetEvent { id, .. }
            | What::DeleteEvent { id, .. } => id,
        }
    }
    /// The name of it for the person, if it is one that they would know. Never for a mail.
    pub fn title(&self) -> Option<&str> {
        match self {
            What::AddTask { title, .. } | What::AddEvent { title, .. } => Some(title),
            What::SetEvent { seen, .. } | What::DeleteEvent { seen, .. } => Some(&seen.title),
            _ => None,
        }
    }
    /// Takes a newer change into this one, if both together are one. This one must not have been sent.
    pub fn merge(&mut self, newer: &What) -> bool {
        match (self, newer) {
            (What::Read { id, read, .. }, What::Read { id: i, read: r, .. }) if id == i => {
                *read = *r;
                true
            }
            (What::Archive { id, until, at, .. }, What::Archive { id: i, until: u, at: a, .. }) if id == i => {
                (*until, *at) = (*u, *a);
                true
            }
            (What::SetTask { list, id, done, title, due, .. }, What::SetTask { list: l, id: i, done: d, title: t, due: u, .. }) if (&*list, &*id) == (l, i) => {
                *done = d.or(*done);
                *title = t.clone().or(title.take());
                *due = u.or(*due);
                true
            }
            (What::SetEvent { calendar, id, title, time, .. }, What::SetEvent { calendar: c, id: i, title: t, time: m, .. }) if (&*calendar, &*id) == (c, i) => {
                *title = t.clone().or(title.take());
                *time = m.or(*time);
                true
            }
            // The same button twice.
            (a, b) => a == b,
        }
    }
    /// Both add a task of the same name. Only one at a time can be told from the tasks that were there.
    pub fn alike(&self, other: &What) -> bool {
        matches!((self, other), (What::AddTask { list, title, .. }, What::AddTask { list: l, title: t, .. }) if (list, title) == (l, t))
    }
    /// Something it is about has got its real id, or another version.
    pub fn follow(&mut self, old: &str, new: &str, version: Option<&str>) {
        if self.id() != old {
            return;
        }
        match self {
            What::SetTask { id, .. } | What::DeleteTask { id, .. } => *id = new.into(),
            What::SetEvent { etag, .. } | What::DeleteEvent { etag, .. } => *etag = version.unwrap_or("").into(),
            _ => {}
        }
    }
}

/// How sending or looking ended when it did not fail.
#[derive(Debug, PartialEq)]
pub enum Done {
    /// As wanted. With how the thing is now, if Google said.
    Yes(Value),
    /// Surely not done, so it can be sent. With the version that it is based on now.
    NotYet(Option<String>),
    /// It was done, and somebody has undone it since. With how the thing is now.
    Undone(Value),
    /// It is left as it is at Google, and this is why.
    Kept(&'static str),
    /// It is not there any more.
    Gone,
}

const CLASH: &str = "It was changed elsewhere in the meantime, and that was kept.";
pub const GUESTS: &str = "Others are invited by now. Change it in Google Calendar.";

/// Asks for what is needed to find out later whether a change was made, and keeps it in the change. Nothing is changed by it,
/// and with an answer there is nothing to send.
pub fn prepare(api: &Api, what: &mut What) -> Result<Option<Done>, Fail> {
    match what {
        What::Read { since, .. } => *since = mail::history(api)?,
        What::Archive { thread, until, at, ids, since, .. } => {
            *since = mail::history(api)?;
            let Some(all) = mail::thread(api, thread)? else { return Ok(Some(Done::Gone)) };
            let seen = |v: &Value| mail::time(v) <= *until || (mail::time(v) <= *at && !labels(v).contains(&"UNREAD"));
            *ids = all.iter().filter(|v| labels(v).contains(&"INBOX") && seen(v)).filter_map(|v| v["id"].as_str().map(Into::into)).collect();
            if ids.is_empty() {
                return Ok(Some(Done::Yes(Value::Null)));
            }
        }
        What::AddTask { list, title, before, .. } => match tasks::named(api, list, title) {
            Err(Fail::Missing) => return Ok(Some(Done::Gone)),
            r => *before = r?.into_iter().map(|t| t.0).collect(),
        },
        What::SetTask { list, id, updated, .. } => match api.get(&task_url(&api.places.tasks, list, id)) {
            Err(Fail::Missing | Fail::Gone) => return Ok(Some(Done::Gone)),
            r => *updated = r?["updated"].as_str().unwrap_or("").into(),
        },
        _ => {}
    }
    Ok(None)
}

fn task_body(done: Option<bool>, title: Option<&str>, due: Option<Due>) -> Value {
    let mut m = Map::new();
    if let Some(d) = done {
        m.insert("status".into(), json!(if d { "completed" } else { "needsAction" }));
        if !d {
            m.insert("completed".into(), Value::Null);
        }
    }
    if let Some(t) = title {
        m.insert("title".into(), json!(t));
    }
    if let Some(d) = due {
        m.insert("due".into(), json!(d.day().map(write_due)));
    }
    Value::Object(m)
}

/// Sends it. A failure says whether it may have been done, see [`unclear`].
pub fn send(api: &Api, what: &What) -> Result<Done, Fail> {
    let p = api.places;
    let or_gone = |r: Result<Value, Fail>| match r {
        Err(Fail::Missing | Fail::Gone) => Ok(Done::Gone),
        r => r.map(Done::Yes),
    };
    match what {
        What::Read { id, read, .. } => {
            let body = if *read { json!({ "removeLabelIds": ["UNREAD"] }) } else { json!({ "addLabelIds": ["UNREAD"] }) };
            or_gone(api.send(Method::Post, &format!("{}/modify", message_url(&p.mail, id)), Some(&body), None))
        }
        What::Archive { ids, .. } => {
            let body = json!({ "ids": ids, "removeLabelIds": ["INBOX"] });
            or_gone(api.send(Method::Post, &format!("{}/users/me/messages/batchModify", p.mail), Some(&body), None))
        }
        What::AddTask { list, title, due, .. } => {
            let body = task_body(None, Some(title), due.map(Due::On));
            or_gone(api.send(Method::Post, &tasks_url(&p.tasks, list), Some(&body), None))
        }
        // Only the fields that were changed here, so a change of another field elsewhere stays.
        What::SetTask { list, id, done, title, due, .. } => or_gone(api.send(Method::Patch, &task_url(&p.tasks, list, id), Some(&task_body(*done, title.as_deref(), *due)), None)),
        What::DeleteTask { list, id } => or_gone(api.send(Method::Delete, &task_url(&p.tasks, list, id), None, None)),
        What::AddEvent { calendar, id, title, start, end } => {
            let body = json!({ "id": id, "summary": title, "start": write_moment(*start, false), "end": write_moment(*end, false) });
            match api.send(Method::Post, &format!("{}?sendUpdates=none", events_url(&p.calendar, calendar)), Some(&body), None) {
                // The id is ours alone, so what is there already is ours.
                Err(Fail::Taken) => look(api, what),
                r => or_gone(r),
            }
        }
        What::SetEvent { calendar, id, etag, title, time, .. } => {
            let mut m = Map::new();
            if let Some(t) = title {
                m.insert("summary".into(), json!(t));
            }
            if let Some((start, end)) = time {
                m.insert("start".into(), write_moment(*start, true));
                m.insert("end".into(), write_moment(*end, true));
            }
            match api.send(Method::Patch, &event_url(&p.calendar, calendar, id), Some(&Value::Object(m)), Some(etag)) {
                Err(Fail::Changed) => refused(api, what),
                r => or_gone(r),
            }
        }
        What::DeleteEvent { calendar, id, etag, .. } => match api.send(Method::Delete, &event_url(&p.calendar, calendar, id), None, Some(etag)) {
            Err(Fail::Changed) => refused(api, what),
            r => or_gone(r),
        },
    }
}

/// Google has said that it is another version now, so the change was surely not made.
fn refused(api: &Api, what: &What) -> Result<Done, Fail> {
    compare(api, what, false).map_err(|f| if unclear(&f) { Fail::Wait(0) } else { f })
}

/// It may have been done all the same.
pub fn unclear(f: &Fail) -> bool {
    matches!(f, Fail::Lost | Fail::Server | Fail::Odd)
}

/// Asks Google whether a change was made whose answer was lost, and changes nothing. If the thing is not as wanted, somebody
/// may have undone the change since, and then theirs is the newer word.
pub fn look(api: &Api, what: &What) -> Result<Done, Fail> {
    compare(api, what, true)
}

/// `lost`: it may have been made.
fn compare(api: &Api, what: &What, lost: bool) -> Result<Done, Fail> {
    let p = api.places;
    let get = |url: &str| match api.get(url) {
        Err(Fail::Missing | Fail::Gone) => Ok(None),
        r => r.map(Some),
    };
    // Gmail remembers what has happened to a mail.
    let undone = |since: &str, ids: &[String], label: &str, added: bool| match mail::labelled(api, since, ids, label, added) {
        Ok(true) => Ok(Done::Undone(Value::Null)),
        Ok(false) => Ok(Done::NotYet(None)),
        Err(Fail::Missing) => Ok(Done::Kept("Gmail cannot say any more whether it was done.")),
        Err(f) => Err(f),
    };
    Ok(match what {
        What::Read { id, read, since } => {
            let Some(v) = get(&format!("{}?format=minimal", message_url(&p.mail, id)))? else { return Ok(Done::Gone) };
            if labels(&v).contains(&"UNREAD") != *read {
                Done::Yes(v)
            } else {
                undone(since, std::slice::from_ref(id), "UNREAD", !*read)?
            }
        }
        What::Archive { thread, ids, since, .. } => {
            let Some(all) = mail::thread(api, thread)? else { return Ok(Done::Gone) };
            if all.iter().any(|v| labels(v).contains(&"INBOX") && ids.iter().any(|id| v["id"].as_str() == Some(id))) {
                undone(since, ids, "INBOX", false)?
            } else {
                Done::Yes(Value::Null)
            }
        }
        What::AddTask { list, title, due, before, .. } => {
            let ours = match tasks::named(api, list, title) {
                Err(Fail::Missing) => return Ok(Done::Gone),
                r => r?.into_iter().find(|(id, v)| !before.contains(id) && tasks::due(v) == *due),
            };
            ours.map_or(Done::NotYet(None), |(_, v)| Done::Yes(v))
        }
        What::SetTask { list, id, done: d, title, due, updated } => {
            let Some(v) = get(&task_url(&p.tasks, list, id))?.filter(|v| v["deleted"] != true) else { return Ok(Done::Gone) };
            let yes = d.is_none_or(|d| (v["status"] == "completed") == d) && title.as_ref().is_none_or(|t| v["title"].as_str() == Some(t)) && due.is_none_or(|d| tasks::due(&v) == d.day());
            if yes {
                Done::Yes(v)
            } else if v["updated"].as_str().unwrap_or("") == updated {
                Done::NotYet(None)
            } else {
                // Google Tasks does not say what has happened to it.
                Done::Kept(CLASH)
            }
        }
        What::DeleteTask { list, id } => match get(&task_url(&p.tasks, list, id))? {
            Some(v) if v["deleted"] != true => Done::NotYet(None),
            _ => Done::Yes(Value::Null),
        },
        What::AddEvent { calendar, id, .. } => match get(&event_url(&p.calendar, calendar, id))? {
            // Also if it is cancelled by now: it was made, and somebody has deleted it since.
            Some(v) => Done::Yes(v),
            None => Done::NotYet(None),
        },
        What::SetEvent { calendar, id, etag, seen, title, time } => {
            let Some(v) = get(&event_url(&p.calendar, calendar, id))? else { return Ok(Done::Gone) };
            let Some(e) = calendar::read(&v) else { return Ok(Done::Gone) };
            let now = (e.start, e.end);
            let wanted = title.as_ref().is_none_or(|t| *t == e.title) && time.is_none_or(|t| t == now);
            // Only what we wanted to change counts. If they changed another field, both changes can stay.
            let free = title.as_ref().is_none_or(|t| e.title == seen.title || *t == e.title) && time.is_none_or(|t| now == (seen.start, seen.end) || t == now);
            if wanted {
                Done::Yes(v)
            } else if e.guests {
                Done::Kept(GUESTS)
            } else if e.etag == *etag || (free && !lost) {
                Done::NotYet(Some(e.etag))
            } else {
                Done::Kept(CLASH)
            }
        }
        What::DeleteEvent { calendar, id, etag, seen } => {
            let Some(e) = get(&event_url(&p.calendar, calendar, id))?.as_ref().and_then(calendar::read) else { return Ok(Done::Yes(Value::Null)) };
            let same = (&e.title, e.start, e.end) == (&seen.title, seen.start, seen.end);
            if e.guests {
                Done::Kept(GUESTS)
            } else if e.etag == *etag || (same && !lost) {
                Done::NotYet(Some(e.etag))
            } else {
                // Somebody has moved or renamed it. What the person wanted to be rid of is not there any more.
                Done::Kept(CLASH)
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_of_the_same_thing_become_one() {
        let set = |done, title: Option<&str>| What::SetTask { list: "l".into(), id: "a".into(), done, title: title.map(Into::into), due: None, updated: String::new() };
        let mut a = set(Some(true), None);
        assert!(a.merge(&set(None, Some("Sail"))) && a.merge(&set(Some(false), None)));
        assert_eq!(a, set(Some(false), Some("Sail")));
        let read = |id: &str, read| What::Read { id: id.into(), read, since: String::new() };
        let mut r = read("a", true);
        assert!(!r.merge(&read("b", true)) && r.merge(&read("a", false)));
        assert_eq!(r, read("a", false));
        // And what is on the disk comes back the same, also a date that was taken away.
        let c = Change {
            n: 1,
            what: What::SetTask { list: "l".into(), id: "a".into(), done: None, title: None, due: Some(Due::Never), updated: "u".into() },
            stage: Stage::Sent,
            tries: 2,
            fails: 0,
            after: 0,
        };
        assert_eq!(serde_json::from_value::<Change>(serde_json::to_value(&c).unwrap()).unwrap(), c);
    }
}
