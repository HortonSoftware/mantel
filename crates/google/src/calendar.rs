//! The calendars, as Google has them, for the days just ahead. After <https://developers.google.com/workspace/calendar/api/guides/sync>.

use crate::api::{plain, Api, Fail};
use crate::http::{escape, query};
use crate::when::*;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

/// So many days ahead are known. A new look at everything is due while there is still a week of them.
const AHEAD: i64 = 14;
const RENEW: i64 = 7;

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub id: String,
    pub title: String,
    pub start: Moment,
    /// Not included.
    pub end: Moment,
    pub link: Option<String>,
    pub etag: String,
    /// Others are invited. A change would write to them, so it is left to Google Calendar.
    pub guests: bool,
    /// The person has said no.
    pub declined: bool,
    /// Minutes before the start. None: those of the calendar.
    pub reminders: Option<Vec<u64>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Calendar {
    pub primary: bool,
    pub writable: bool,
    pub reminders: Vec<u64>,
    pub events: BTreeMap<String, Event>,
    /// How to hear what is different. None: everything has to be looked at.
    token: Option<String>,
    /// The first day that is known.
    from: i64,
}

pub type Calendars = BTreeMap<String, Calendar>;

pub fn events_url(base: &str, calendar: &str) -> String {
    format!("{base}/calendars/{}/events", escape(calendar))
}
pub fn event_url(base: &str, calendar: &str, id: &str) -> String {
    // The person is asked nothing about guests, so nobody is written to.
    format!("{}/{}?sendUpdates=none", events_url(base, calendar), escape(id))
}

fn moment(v: &Value) -> Option<Moment> {
    match v["dateTime"].as_str() {
        Some(t) => read_time(t).map(Moment::At),
        None => read_day(v["date"].as_str()?).map(Moment::Day),
    }
}

/// For Google. In a change the other kind of time has to be taken away.
pub fn write_moment(m: Moment, change: bool) -> Value {
    let mut map = Map::new();
    let (key, other, text) = match m {
        Moment::At(t) => ("dateTime", "date", write_time(t)),
        Moment::Day(d) => ("date", "dateTime", write_day(d)),
    };
    map.insert(key.into(), json!(text));
    if change {
        map.insert(other.into(), Value::Null);
    }
    Value::Object(map)
}

fn popups(list: &Value) -> Vec<u64> {
    list.as_array().into_iter().flatten().filter(|r| r["method"] == "popup").filter_map(|r| r["minutes"].as_u64()).collect()
}

/// None: it is gone, or not something to show.
pub fn read(v: &Value) -> Option<Event> {
    // Where somebody works that day is no appointment.
    if v["status"] == "cancelled" || v["eventType"] == "workingLocation" {
        return None;
    }
    let guests = v["attendees"].as_array().map(Vec::as_slice).unwrap_or_default();
    let title = plain(v["summary"].as_str().unwrap_or(""), 200);
    let r = &v["reminders"];
    Some(Event {
        id: v["id"].as_str()?.into(),
        title: if title.is_empty() { "No title".into() } else { title },
        start: moment(&v["start"])?,
        end: moment(&v["end"])?,
        link: v["htmlLink"].as_str().map(Into::into),
        etag: v["etag"].as_str().unwrap_or("").into(),
        guests: guests.iter().any(|g| g["self"] != true),
        declined: guests.iter().any(|g| g["self"] == true && g["responseStatus"] == "declined"),
        reminders: (r["useDefault"] == false).then(|| popups(&r["overrides"])),
    })
}

impl Calendar {
    fn near(&self, e: &Event, zone: Zone) -> bool {
        e.end.begins(zone) > zone.midnight(self.from) && e.start.begins(zone) < zone.midnight(self.from + AHEAD)
    }
    /// Takes an event as Google has it now.
    pub fn put(&mut self, v: &Value, zone: Zone) {
        match read(v).filter(|e| self.near(e, zone)) {
            Some(e) => drop(self.events.insert(e.id.clone(), e)),
            None => drop(v["id"].as_str().and_then(|id| self.events.remove(id))),
        }
    }
}

/// `relist`: also look which calendars there are.
pub fn sync(api: &Api, all: &mut Calendars, relist: bool, many: bool, zone: Zone) -> Result<(), Fail> {
    if !many {
        all.entry("primary".into()).or_insert_with(|| Calendar { primary: true, writable: true, ..Calendar::default() });
    } else if relist || all.is_empty() {
        list(api, all)?;
    }
    let today = zone.day(api.now);
    let mut gone = Vec::new();
    for (id, c) in all.iter_mut() {
        // Tomorrow comes, and with it a day that nobody has asked about.
        if c.token.is_some() && !(c.from..c.from + AHEAD - RENEW).contains(&today) {
            c.token = None;
        }
        let one = match changes(api, id, c, today, zone) {
            Err(Fail::Gone) => {
                c.token = None;
                changes(api, id, c, today, zone)
            }
            r => r,
        };
        match one {
            Ok(()) => {}
            // One calendar that is closed to us must not hide the others.
            Err(Fail::Missing | Fail::Refused(403, _)) if many => gone.push(id.clone()),
            Err(e) => return Err(e),
        }
    }
    all.retain(|id, _| !gone.contains(id));
    Ok(())
}

fn list(api: &Api, all: &mut Calendars) -> Result<(), Fail> {
    let mut found = Calendars::new();
    api.pages(&format!("{}/users/me/calendarList?maxResults=250", api.places.calendar), |v| {
        for c in v["items"].as_array().into_iter().flatten() {
            // Those that the person sees in Google Calendar.
            let shown = c["primary"] == true || c["selected"] == true;
            let readable = c["accessRole"] != "freeBusyReader";
            let (Some(id), true) = (c["id"].as_str(), shown && readable && c["deleted"] != true && c["hidden"] != true) else { continue };
            let mut calendar = all.get(id).cloned().unwrap_or_default();
            calendar.primary = c["primary"] == true;
            calendar.writable = matches!(c["accessRole"].as_str(), Some("owner" | "writer" | "writerWithoutPrivateAccess"));
            calendar.reminders = popups(&c["defaultReminders"]);
            found.insert(id.into(), calendar);
        }
    })?;
    *all = found;
    Ok(())
}

const FIELDS: &str = "nextPageToken,nextSyncToken,defaultReminders,items(id,status,summary,start,end,htmlLink,etag,eventType,attendees(self,responseStatus),reminders)";

/// Nothing is taken over before all pages are here.
fn changes(api: &Api, id: &str, c: &mut Calendar, today: i64, zone: Zone) -> Result<(), Fail> {
    // The parameters that stay the same have to be the same in every request of a chain.
    let same = query(&[("singleEvents", "true"), ("maxResults", "250"), ("fields", FIELDS)]);
    let url = match &c.token {
        Some(t) => format!("{}?{same}&syncToken={}", events_url(&api.places.calendar, id), escape(t)),
        // A day more at the beginning, for what goes on past midnight and for people who travel.
        None => {
            let (from, to) = (write_time(zone.midnight(today - 1)), write_time(zone.midnight(today - 1 + AHEAD)));
            format!("{}?{same}&{}", events_url(&api.places.calendar, id), query(&[("timeMin", &from), ("timeMax", &to)]))
        }
    };
    let mut new = if c.token.is_some() { c.clone() } else { Calendar { events: BTreeMap::new(), from: today - 1, ..c.clone() } };
    let mut token = None;
    api.pages(&url, |v| {
        if let Some(t) = v["nextSyncToken"].as_str() {
            token = Some(t.to_string());
        }
        if v["defaultReminders"].is_array() {
            new.reminders = popups(&v["defaultReminders"]);
        }
        for e in v["items"].as_array().into_iter().flatten() {
            new.put(e, zone);
        }
    })?;
    // Without one the next look is at everything again, which is right as well.
    new.token = token;
    *c = new;
    Ok(())
}

/// The reminders of an event as moments.
fn reminders<'a>(e: &'a Event, usual: &'a [u64], zone: Zone) -> impl Iterator<Item = u64> + 'a {
    let start = e.start.begins(zone);
    let list = if e.declined { &[] } else { e.reminders.as_deref().unwrap_or(usual) };
    list.iter().map(move |m| start.saturating_sub(m * MINUTE))
}
/// The last reminder that has come up, as long as the event is not over.
pub fn reminded(e: &Event, usual: &[u64], now: u64, zone: Zone) -> Option<u64> {
    reminders(e, usual, zone).filter(|t| *t <= now && now < e.end.begins(zone)).max()
}
/// The first that is still to come.
pub fn reminds(e: &Event, usual: &[u64], now: u64, zone: Zone) -> Option<u64> {
    reminders(e, usual, zone).filter(|t| *t > now).min()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reminders_are_those_of_the_event_or_the_calendar() {
        let zone = Zone::Fixed(0);
        let v = json!({ "id": "a", "summary": "Boat trip", "start": { "dateTime": "2026-12-27T17:00:00Z" }, "end": { "dateTime": "2026-12-27T18:00:00Z" }, "reminders": { "useDefault": true } });
        let e = read(&v).unwrap();
        let start = e.start.begins(zone);
        let usual = [10, 60];
        assert_eq!(reminded(&e, &usual, start - 61 * MINUTE, zone), None);
        assert_eq!(reminds(&e, &usual, start - 61 * MINUTE, zone), Some(start - HOUR));
        assert_eq!(reminded(&e, &usual, start - 5 * MINUTE, zone), Some(start - 10 * MINUTE));
        assert_eq!(reminded(&e, &usual, start + HOUR, zone), None, "it is over");
        let own = Event { reminders: Some(vec![]), ..e.clone() };
        assert_eq!(reminds(&own, &usual, 0, zone), None);
        assert_eq!(reminds(&Event { declined: true, ..e }, &usual, 0, zone), None);
    }
}
