//! What the calendar of the bar gets: the topic `days`, and the answer for other days than those.

use crate::calendar::within;
use crate::engine::{event_notice, Phase, State, Trouble};
use crate::outbox::Part;
use crate::when::*;
use mantel_protocol::days::{Days, Event, MAX_EVENTS};
use mantel_protocol::item::Action;
use mantel_protocol::json;

/// So many bytes of events fit into a line together with everything else.
const ROOM: usize = 700_000;

/// Everything from day `from` to before day `until`, with what is still on its way to Google.
pub fn days(s: &State, from: i64, until: i64, zone: Zone) -> Days {
    let several = s.calendars.len() > 1;
    let mut days = Days { from: write_day(from), until: write_day(until), ..Days::default() };
    let mut size = 0;
    for a in s.everything(zone).into_iter().filter(|a| !a.event.declined && within(&a.event, from, until, zone)) {
        let e = &a.event;
        size += 300 + e.title.len() + 2 * (a.calendar.len() + e.id.len());
        if days.events.len() == MAX_EVENTS || size > ROOM {
            // They come by their start, so all days before this one are whole.
            days.until = write_day(zone.day(e.start.begins(zone)).clamp(from, until));
            break;
        }
        let which = json!({ "calendar": a.calendar, "id": e.id });
        let (start, end) = match (e.start, e.end) {
            (Moment::Day(a), Moment::Day(b)) => (write_day(a), write_day(b.max(a + 1))),
            (a, b) => {
                // In the night when the clocks go back, an end can look as if it were before the start.
                let start = zone.local(a.begins(zone));
                let end = zone.local(b.begins(zone)).max(start.clone());
                (start, end)
            }
        };
        days.events.push(Event {
            id: event_notice(&a.calendar, &e.id),
            title: e.title.clone(),
            start,
            end,
            // The main one is called by the address of the person, which says nothing to them.
            calendar: s.calendars.get(&a.calendar).filter(|c| several && !c.name.is_empty() && !(c.primary && c.name.contains('@'))).map(|c| c.name.clone()),
            action: e.link.is_some().then(|| Action::with("open_event", which.clone())),
            delete: (a.writable && !e.guests).then(|| Action::with("delete_event", which)),
        });
    }
    let pace = s.pace(Part::Calendar);
    let off = !s.allows(Part::Calendar) || matches!(pace.trouble, Some(Trouble::NotOn | Trouble::NotAllowed));
    // Before the first look the command says that the calendar is not here yet. Without it the bar would keep the event for
    // itself, and Google would never get it.
    let coming = pace.ok == 0 && s.calendars.is_empty();
    let takes = s.phase == Phase::In && !off && (coming || s.calendars.values().any(|c| c.primary && c.writable));
    days.add = takes.then(|| Action::new("add_event"));
    days
}

/// The days that are kept in step. Before the calendar is here, and for nobody, these are none.
pub fn known(s: &State, now: u64, zone: Zone) -> Days {
    let today = zone.day(now);
    let (from, until) = s.window().unwrap_or((today, today));
    days(s, from, until, zone)
}
