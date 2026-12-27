//! What the bar gets: one island, one panel, and notices.

use crate::engine::{mail_notice, Phase, State, Trouble};
use crate::outbox::{Part as Of, PARTS};
use crate::when::*;
use mantel_protocol::item::*;
use mantel_protocol::json;

pub const ISLAND: &str = "island";
pub const PANEL: &str = "panel";
const MOST_ROWS: usize = 30;

fn text(text: impl Into<String>, role: TextRole) -> Part {
    Part::Text { text: text.into(), role }
}
fn glyph(name: &str) -> Option<Mark> {
    Some(Mark::Glyph(name.into()))
}
fn button(label: &str, role: ButtonRole, action: Action) -> Part {
    Part::Button { label: label.into(), icon: None, role, press: Press::Action(action) }
}
fn note(text: impl Into<String>) -> Part {
    Part::Note { text: text.into(), role: Tone::Warning }
}

/// "Today", "Tomorrow", "Yesterday" or "Dec 24".
fn day_name(day: i64, today: i64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    match day - today {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        -1 => "Yesterday".into(),
        _ => {
            let (y, m, d) = date_of(day);
            let year = if y == date_of(today).0 { String::new() } else { format!(", {y}") };
            format!("{} {d}{year}", MONTHS[(m - 1) as usize])
        }
    }
}

fn span(start: Moment, end: Moment, today: i64, zone: Zone) -> String {
    match (start, end) {
        (Moment::At(a), Moment::At(b)) => {
            let at = |t: u64| if zone.day(t) == today { zone.clock(t) } else { format!("{} {}", day_name(zone.day(t), today), zone.clock(t)) };
            if a == b {
                at(a)
            } else {
                format!("{} \u{2013} {}", at(a), at(b))
            }
        }
        _ => "All day".into(),
    }
}

pub fn items(s: &State, now: u64, zone: Zone) -> Items {
    let mut all = Items::new();
    let island = |parts| Item::Island(Island { label: "Google".into(), parts, open: Some(PANEL.into()), action: None });
    let panel = |parts| Item::Panel(Panel { title: "Google".into(), parts });
    let mark = |g: &str, label: Option<&str>| Part::Icon { mark: Mark::Glyph(g.into()), label: label.map(Into::into) };

    if s.asking.is_some() {
        let parts = vec![mark("globe", None), text("Sign in in the browser", TextRole::Body)];
        let cancel = button("Cancel", ButtonRole::Normal, Action::new("cancel_sign_in"));
        all.insert("signing".into(), Item::Activity(Activity { label: "Signing in to Google".into(), parts, more: vec![cancel], urgency: Urgency::Normal, open: Some(PANEL.into()), action: None }));
    }
    if s.phase != Phase::In {
        let mut parts = Vec::new();
        match s.phase {
            Phase::Expired => parts.push(note("Google has ended the sign-in. Sign in again.")),
            Phase::BadClient => parts.push(note("Google does not know the client ID and secret any more.")),
            _ => {}
        }
        if s.asking.is_some() {
            parts.push(button("Cancel", ButtonRole::Normal, Action::new("cancel_sign_in")));
        } else {
            let known = !matches!(s.phase, Phase::NoClient | Phase::BadClient);
            if known {
                parts.push(button("Sign in", ButtonRole::Primary, Action::new("sign_in")));
            }
            parts.push(button("Set up", if known { ButtonRole::Normal } else { ButtonRole::Primary }, Action::new("set_up")));
        }
        let sign = if matches!(s.phase, Phase::Expired | Phase::BadClient) { "warning" } else { "calendar" };
        all.insert(ISLAND.into(), island(vec![mark(sign, Some("Google, not signed in"))]));
        all.insert(PANEL.into(), panel(parts));
        return all;
    }

    let today = zone.day(now);
    let events = s.events(zone);
    let (mails, unread) = s.mails();
    let tasks = s.tasks();

    // The island: how many unread, and what comes next today.
    let mut parts = Vec::new();
    if s.allows(Of::Mail) {
        parts.push(mark("mail", Some("Unread mail")));
        parts.push(text(if s.inbox.looked { unread.to_string() } else { "\u{2013}".into() }, TextRole::Number));
    }
    let next = events.iter().filter(|a| !a.event.declined).find_map(|a| match a.event.start {
        Moment::At(t) if t > now && zone.day(t) == today => Some((t, &a.event.title)),
        _ => None,
    });
    if let Some((t, title)) = next {
        parts.push(text(zone.clock(t), TextRole::Number));
        parts.push(text(title.clone(), TextRole::Body));
    }
    if parts.is_empty() {
        parts.push(mark("calendar", Some("Google")));
    }
    all.insert(ISLAND.into(), island(parts));

    // The panel.
    let mut parts = Vec::new();
    if !s.line || s.unreachable > 0 {
        parts.push(note("Offline"));
    }
    for of in PARTS {
        let name = ["Calendar", "Tasks", "Gmail"][of as usize];
        let p = s.pace(of);
        match p.trouble {
            _ if !s.allows(of) => parts.push(note(format!("{name} was not allowed."))),
            Some(Trouble::NotAllowed) => parts.push(note(format!("{name} was not allowed."))),
            Some(Trouble::NotOn) => parts.push(note(format!("{name} is not switched on in your Google project."))),
            Some(Trouble::Late) if p.ok > 0 => parts.push(note(format!("{name} is from {}.", zone.clock(p.ok)))),
            Some(Trouble::Late) => parts.push(note(format!("{name} does not answer."))),
            None => {}
        }
    }
    if PARTS.iter().any(|p| !s.allows(*p) || s.pace(*p).trouble == Some(Trouble::NotAllowed)) && s.asking.is_none() {
        parts.push(button("Sign in again", ButtonRole::Normal, Action::new("sign_in")));
    }

    let (from, to) = (zone.midnight(today), zone.midnight(today + 1));
    let still = |a: &&crate::engine::Ahead| {
        let (start, end) = (a.event.start.begins(zone), a.event.end.begins(zone));
        // An event without length is over once it has begun.
        !a.event.declined && start < to && end > from && end.max(start + 1) > now
    };
    let ahead: Vec<_> = events.iter().filter(still).take(MOST_ROWS).collect();
    if !ahead.is_empty() {
        parts.push(text("Today", TextRole::Heading));
    }
    for a in ahead {
        let e = &a.event;
        parts.push(Part::Row(Row {
            id: crate::engine::event_notice(&a.calendar, &e.id),
            title: e.title.clone(),
            detail: Some(span(e.start, e.end, today, zone)),
            icon: glyph("calendar"),
            parts: Vec::new(),
            action: e.link.is_some().then(|| Action::with("open_event", json!({ "calendar": a.calendar, "id": e.id }))),
        }));
    }
    if !tasks.is_empty() {
        parts.push(text("Tasks", TextRole::Heading));
    }
    for t in tasks.iter().take(MOST_ROWS) {
        let which = json!({ "list": t.list, "id": t.id });
        parts.push(Part::Row(Row {
            id: format!("task-{}", t.id),
            title: t.task.title.clone(),
            detail: t.task.due.map(|d| day_name(d, today)),
            icon: None,
            parts: vec![Part::Switch { label: format!("{} done", t.task.title), on: t.done, action: Action::with("tick_task", which.clone()) }],
            action: t.task.link.is_some().then(|| Action::with("open_task", which)),
        }));
    }
    if !mails.is_empty() {
        parts.push(text("Unread", TextRole::Heading));
    }
    for m in &mails {
        let which = json!({ "id": m.id });
        let small = |label: &str, g: &str, command: &str| Part::Button { label: label.into(), icon: glyph(g), role: ButtonRole::Normal, press: Press::Action(Action::with(command, which.clone())) };
        parts.push(Part::Row(Row {
            id: mail_notice(&m.id),
            title: m.from.clone(),
            detail: Some(m.subject.clone()),
            icon: None,
            parts: vec![small("Mark read", "mail-open", "mark_read"), small("Archive", "archive", "archive")],
            action: Some(Action::with("open_mail", which.clone())),
        }));
    }
    let who = s.kept.owner.clone().unwrap_or_else(|| "Google".into());
    parts.push(Part::Row(Row { id: "account".into(), title: who, icon: glyph("person"), parts: vec![button("Sign out", ButtonRole::Normal, Action::new("sign_out"))], ..Row::default() }));
    all.insert(PANEL.into(), panel(parts));

    notices(s, &mut all, &mails, now, zone);
    all
}

fn notices(s: &State, all: &mut Items, mails: &[&crate::mail::Mail], now: u64, zone: Zone) {
    let show = |id: &str, time: u64| if s.cards.get(id) == Some(&time) { Show::Card } else { Show::History };
    let hide = |id: &str| Action::with("hide", json!({ "id": id }));
    for m in mails.iter().filter(|m| s.kept.noticed.contains(&m.id)) {
        let id = mail_notice(&m.id);
        let which = json!({ "id": m.id });
        let small = |label: &str, g: &str, command: &str| NoticeButton { label: label.into(), icon: glyph(g), role: ButtonRole::Normal, action: Action::with(command, which.clone()), field: None };
        let notice = Notice {
            source: "Gmail".into(),
            title: m.from.clone(),
            text: Some(if m.text.is_empty() { m.subject.clone() } else { format!("{}\n{}", m.subject, m.text) }),
            icon: glyph("mail"),
            time: m.time.max(1),
            group: Some(format!("thread-{}", m.thread)),
            show: show(&id, m.time),
            buttons: vec![small("Mark read", "mail-open", "mark_read"), small("Archive", "archive", "archive")],
            action: Some(Action::with("open_mail", which.clone())),
            leads: None,
            dismiss: hide(&id),
        };
        all.insert(id, Item::Notice(notice));
    }
    let today = zone.day(now);
    // The newest, if somebody has set very many.
    let mut up = s.reminders(now, zone);
    up.sort_by_key(|r| std::cmp::Reverse(r.1));
    for (id, time, a) in up.into_iter().take(MOST_ROWS) {
        let e = &a.event;
        let notice = Notice {
            source: "Calendar".into(),
            title: e.title.clone(),
            text: Some(match e.start {
                Moment::Day(d) => format!("{}, all day", day_name(d, today)),
                Moment::At(_) => span(e.start, e.end, today, zone),
            }),
            icon: glyph("calendar"),
            time,
            group: None,
            show: show(&id, time),
            buttons: Vec::new(),
            action: e.link.is_some().then(|| Action::with("open_event", json!({ "calendar": a.calendar, "id": e.id }))),
            leads: None,
            dismiss: hide(&id),
        };
        all.insert(id, Item::Notice(notice));
    }
    for (id, said) in &s.said {
        let notice = Notice {
            source: "Google".into(),
            title: said.title.into(),
            text: Some(said.text.clone()),
            icon: glyph("warning"),
            time: said.time,
            group: None,
            show: Show::Card,
            buttons: Vec::new(),
            action: None,
            leads: None,
            dismiss: hide(id),
        };
        all.insert(id.clone(), Item::Notice(notice));
    }
}
