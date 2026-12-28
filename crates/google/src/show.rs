//! What the bar gets: one island, one panel with the mail and the day side by side, and notices.

use crate::api::plain;
use crate::engine::{event_notice, mail_notice, Ahead, Phase, State, Trouble};
use crate::letter::{pieces, sender, Letter, Stage, MOST_TEXT};
use crate::mail::MOST_SHOWN;
use crate::outbox::{Part as Of, PARTS};
use crate::prose::Text;
use crate::when::*;
use mantel_protocol::item::*;
use mantel_protocol::json;

pub const ISLAND: &str = "island";
pub const PANEL: &str = "panel";
const MOST_ROWS: usize = 30;
const MOST_TASKS: usize = 100;
/// In bytes: what events and tasks may take of the items, and what is left free for what stands around the lists.
const DAY_ROOM: usize = 70 * 1024;
const SPARE: usize = 8 * 1024;

fn text(text: impl Into<String>, role: TextRole) -> Part {
    Part::Text { text: text.into(), role }
}
fn glyph(name: &str) -> Option<Mark> {
    Some(Mark::Glyph(name.into()))
}
fn button(label: &str, role: ButtonRole, action: Action) -> Part {
    Part::Button { label: label.into(), icon: None, role, press: Press::Action(action) }
}
fn sign(label: &str, icon: &str, action: Action) -> Part {
    Part::Button { label: label.into(), icon: glyph(icon), role: ButtonRole::Normal, press: Press::Action(action) }
}
fn plain_note(text: &str) -> Part {
    Part::Note { text: text.into(), role: Tone::Neutral }
}
fn loading() -> Part {
    Part::Progress { level: Level::Unknown, label: "Loading".into() }
}
fn size<T: serde::Serialize>(v: &T) -> usize {
    serde_json::to_vec(v).map_or(0, |v| v.len())
}
/// Leaves out what does not fit into so many bytes, and all that comes after it. True if there was such.
fn fit(parts: &mut Vec<Part>, mut room: usize) -> bool {
    let fits = |p: &&Part| {
        let long = size(*p) + 1;
        let yes = long <= room;
        room = room.saturating_sub(long);
        yes
    };
    let keep = parts.iter().take_while(fits).count();
    let cut = keep < parts.len();
    parts.truncate(keep);
    cut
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
        let glyph = if matches!(s.phase, Phase::Expired | Phase::BadClient) { "warning" } else { "calendar" };
        all.insert(ISLAND.into(), island(vec![mark(glyph, Some("Google, not signed in"))]));
        all.insert(PANEL.into(), panel(parts));
        return all;
    }

    let today = zone.day(now);
    let events = s.events(zone);
    let (mails, unread) = s.mails();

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

    // The panel comes last: with a long mail it takes all the room that is left.
    notices(s, &mut all, &mails, now, zone);
    let on = |of: Of| s.allows(of) && !matches!(s.pace(of).trouble, Some(Trouble::NotAllowed | Trouble::NotOn));
    let (mail, dated) = (on(Of::Mail), on(Of::Calendar) || on(Of::Tasks));
    let who = s.kept.owner.clone().unwrap_or_else(|| "Google".into());
    let account = Part::Row(Row { id: "account".into(), title: who, icon: glyph("person"), parts: vec![button("Sign out", ButtonRole::Normal, Action::new("sign_out"))], ..Row::default() });
    if !mail && !dated {
        // There is only something to set right. Without a section the panel is as small as that.
        let mut parts = troubles(s, zone);
        parts.push(account);
        all.insert(PANEL.into(), panel(parts));
        return all;
    }
    let mut sections = Vec::new();
    if dated {
        sections.push(day(s, on(Of::Calendar), on(Of::Tasks), now, zone));
    }
    if mail {
        let used = size(&all) + sections.iter().map(size).sum::<usize>();
        let room = MAX_ITEMS_BYTES.saturating_sub(used + SPARE);
        sections.insert(
            0,
            match &s.letter {
                Some(l) => letter(s, l, now, zone, room),
                None => inbox(s, now, zone, room),
            },
        );
    }
    if let Some(last) = sections.last_mut().filter(|l| l.id == "day" || s.letter.is_none()) {
        last.parts.push(account);
    }
    let main = &mut sections[0];
    main.main = true;
    // An open mail is not the place for what is wrong elsewhere.
    if !mail || s.letter.is_none() {
        main.parts.splice(0..0, troubles(s, zone));
    }
    all.insert(PANEL.into(), panel(sections.into_iter().map(Part::Section).collect()));
    all
}

/// What is wrong, and what the person can do about it.
fn troubles(s: &State, zone: Zone) -> Vec<Part> {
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
    if PARTS.iter().any(|p| s.allows(*p) && s.pace(*p).trouble == Some(Trouble::NotOn)) {
        parts.push(button("Switch on", ButtonRole::Primary, Action::new("switch_on")));
    }
    if PARTS.iter().any(|p| !s.allows(*p) || s.pace(*p).trouble == Some(Trouble::NotAllowed)) && s.asking.is_none() {
        parts.push(button("Sign in again", ButtonRole::Normal, Action::new("sign_in")));
    }
    parts
}

/// The time of today, or a day.
fn short(at: u64, now: u64, zone: Zone) -> String {
    if zone.day(at) == zone.day(now) {
        zone.clock(at)
    } else {
        day_name(zone.day(at), zone.day(now))
    }
}

/// An answer about this part is on its way, as far as anybody knows.
fn coming(s: &State, of: Of) -> bool {
    s.line && s.unreachable == 0 && s.pace(of).trouble.is_none()
}

fn inbox(s: &State, now: u64, zone: Zone, room: usize) -> Section {
    let mut parts = Vec::new();
    for t in s.talks() {
        let (m, which) = (t.mail, json!({ "id": t.id }));
        let read = if t.unread {
            sign("Mark read", "mail-open", Action::with("mark_read", json!({ "id": t.id, "conversation": true })))
        } else {
            sign("Mark unread", "mail", Action::with("mark_unread", json!({ "id": m.id })))
        };
        parts.push(Part::Row(Row {
            id: format!("talk-{}", t.id),
            title: if t.count > 1 { format!("{} ({})", m.from, t.count) } else { m.from.clone() },
            detail: Some(m.subject.clone()),
            text: (!m.text.is_empty()).then(|| m.text.clone()),
            aside: Some(short(m.time, now, zone)),
            strong: t.unread,
            parts: vec![read, sign("Archive", "archive", Action::with("archive", which.clone()))],
            action: Some(Action::with("open_letter", which)),
            ..Row::default()
        }));
    }
    let nothing = parts.is_empty();
    let full = fit(&mut parts, room);
    let coming = coming(s, Of::Mail);
    if !s.inbox.looked {
        parts.extend(coming.then(loading));
    } else if s.inbox.asked < s.want && coming {
        parts.push(loading());
    } else if !full && s.want < MOST_SHOWN && (s.inbox.more || s.inbox.talks.len() > s.want) {
        parts.push(button("Older", ButtonRole::Normal, Action::new("older")));
    } else if full || s.inbox.more || s.inbox.rest {
        parts.push(plain_note("The rest is in Gmail."));
    } else if nothing {
        parts.push(text("No mail", TextRole::Caption));
    }
    Section { id: "inbox".into(), title: "Inbox".into(), parts, ..Section::default() }
}

fn letter(s: &State, l: &Letter, now: u64, zone: Zone, room: usize) -> Section {
    let which = json!({ "id": l.thread });
    // One page at a time, for each costs a browser: the last one that was unfolded.
    let paged = l.open.iter().rev().find_map(|id| l.pages.iter().find(|p| p.mail.id == *id)?.sheet.as_ref().map(|s| (id, s)));
    let gmail = || sign("Open in Gmail", "open", Action::with("open_mail", which.clone()));
    let mut parts = Vec::new();
    match l.stage {
        Stage::Loading => parts.extend([loading(), gmail()]),
        Stage::Failed(why) => parts.extend([note(why), button("Try again", ButtonRole::Primary, Action::with("open_letter", which.clone())), gmail()]),
        Stage::Here => {
            parts.push(sign("Archive", "archive", Action::with("archive", which.clone())));
            // Not an own answer: that is not in the inbox, so nobody would see it unread there.
            let newest = l.pages.iter().find(|p| p.mail.inbox).or(l.pages.first());
            parts.extend(newest.map(|p| sign("Mark unread", "mail", Action::with("mark_unread", json!({ "id": p.mail.id })))));
            parts.push(gmail());
            if let Some((id, _)) = paged.filter(|p| p.1.has_web()) {
                if !s.pictures_on(id) {
                    parts.push(sign("Show pictures", "picture", Action::with("show_pictures", json!({ "id": id }))));
                }
            }
        }
    }
    let mut left = MOST_TEXT;
    for p in &l.pages {
        let (m, open) = (&p.mail, l.open.contains(&p.mail.id));
        let today = zone.day(m.time) == zone.day(now);
        parts.push(Part::Row(Row {
            id: format!("letter-{}", m.id),
            title: m.from.clone(),
            detail: (!m.address.is_empty() && m.address != m.from).then(|| m.address.clone()),
            text: (!open && !m.text.is_empty()).then(|| m.text.clone()),
            aside: Some(if today { zone.clock(m.time) } else { format!("{}, {}", short(m.time, now, zone), zone.clock(m.time)) }),
            action: (l.pages.len() > 1).then(|| Action::with("unfold", json!({ "id": m.id }))),
            ..Row::default()
        }));
        if !open {
            continue;
        }
        if !p.files.is_empty() {
            parts.push(text(format!("Attached: {}", p.files.join(", ")), TextRole::Caption));
        }
        let sheet = paged.filter(|s| *s.0 == m.id).map(|s| s.1);
        let (mut all, used, cut) = pieces(sheet.map_or(&p.text, |s| &s.text), left);
        left -= used;
        if all.is_empty() && sheet.is_some() {
            // The page needs a text to stand for, also if there are no words in it.
            all.push(Text { text: if m.text.is_empty() { "No text".into() } else { m.text.clone() }, ..Text::default() });
        }
        let cut = cut || p.cut;
        if cut && sheet.is_some() {
            // Only the text ends here, and the page may have all of it. So it goes with the text and is seen when that is.
            all.push(Text { text: "The rest is in Gmail.".into(), ..Text::default() });
        }
        if all.is_empty() && !cut {
            parts.push(text("No text", TextRole::Caption));
        }
        let mut input = json!({ "id": m.id });
        if s.pictures_on(&m.id) {
            input["pictures"] = json!(true);
        }
        let mut page = sheet.map(|_| Action::with("read_page", input));
        parts.extend(all.into_iter().map(|t| Part::Prose { text: t.text, links: t.links, page: page.take() }));
        if !s.pictures && sheet.is_some_and(|p| p.has_web()) && s.pictures_on(&m.id) {
            // Not where "Show pictures" was: this one lasts, and the second click of two would land on it.
            parts.extend(sender(m).map(|a| Part::Switch {
                label: "Always show pictures from this sender".into(),
                on: s.kept.senders.contains(&a),
                action: Action::with("always_pictures", json!({ "id": m.id })),
            }));
        }
        if sheet.is_some() {
            continue;
        }
        if cut {
            parts.extend([plain_note("The rest is in Gmail."), gmail()]);
        } else if p.text.left_out {
            parts.push(text("Earlier text is in Gmail.", TextRole::Caption));
        }
    }
    if fit(&mut parts, room) {
        parts.extend([plain_note("The rest is in Gmail."), gmail()]);
    } else if l.more {
        parts.extend([plain_note("Earlier mails are in Gmail."), gmail()]);
    }
    Section { id: format!("mail-{}", l.thread), title: l.title.clone(), back: Some(Action::new("close_letter")), parts, ..Section::default() }
}

/// What is on today, and the tasks.
fn day(s: &State, calendar: bool, tasks: bool, now: u64, zone: Zone) -> Section {
    let today = zone.day(now);
    let mut parts = Vec::new();
    let (from, to) = (zone.midnight(today), zone.midnight(today + 1));
    let still = |a: &Ahead| {
        let (start, end) = (a.event.start.begins(zone), a.event.end.begins(zone));
        // An event without length is over once it has begun.
        !a.event.declined && start < to && end > from && end.max(start + 1) > now
    };
    for a in s.events(zone).into_iter().filter(still).take(MOST_ROWS) {
        let e = &a.event;
        parts.push(Part::Row(Row {
            id: event_notice(&a.calendar, &e.id),
            title: e.title.clone(),
            detail: Some(span(e.start, e.end, today, zone)),
            icon: glyph("calendar"),
            action: e.link.is_some().then(|| Action::with("open_event", json!({ "calendar": a.calendar, "id": e.id }))),
            ..Row::default()
        }));
    }
    let mut waits = false;
    if calendar && parts.is_empty() {
        if s.pace(Of::Calendar).ok > 0 {
            parts.push(text("Nothing planned", TextRole::Caption));
        } else if coming(s, Of::Calendar) {
            parts.push(loading());
            waits = true;
        }
    }
    let title = if calendar { "Today" } else { "Tasks" };
    if tasks {
        if calendar {
            parts.push(text("Tasks", TextRole::Heading));
        }
        // One bar is enough for both.
        if s.lists.is_empty() && s.pace(Of::Tasks).ok == 0 && !waits && coming(s, Of::Tasks) {
            parts.push(loading());
        }
        // Before the lists are here, there is nowhere to add it to.
        if !s.lists.is_empty() {
            parts.push(Part::Field { id: "new-task".into(), label: "Add a task".into(), action: Action::new("add_task") });
        }
        let mut all = s.tasks();
        all.truncate(MOST_TASKS);
        let mut lists: Vec<_> = s.lists.iter().collect();
        lists.sort_by_key(|l| l.1.place);
        for (id, list) in &lists {
            let mut own = all.iter().filter(|t| t.list == **id).map(|t| task(s, t, today)).peekable();
            if lists.len() > 1 && own.peek().is_some() && !list.name.is_empty() {
                parts.push(text(list.name.clone(), TextRole::Heading));
            }
            parts.extend(own);
        }
        // Their list is gone, or not here yet.
        parts.extend(all.iter().filter(|t| !s.lists.contains_key(&t.list)).map(|t| task(s, t, today)));
    }
    fit(&mut parts, DAY_ROOM);
    Section { id: "day".into(), title: title.into(), parts, ..Section::default() }
}

fn task(s: &State, t: &crate::engine::Todo, today: i64) -> Part {
    let first = s.first_id(&t.id);
    let which = json!({ "list": t.list, "id": first });
    let edit = Edit {
        id: format!("task-{first}"),
        label: "Task".into(),
        text: t.task.title.clone(),
        action: Action::with("change_task", which.clone()),
        parts: vec![
            Part::Day { label: "Day".into(), day: t.task.due.map(write_day), action: Action::with("set_task_day", which.clone()) },
            button("Delete", ButtonRole::Danger, Action::with("delete_task", which.clone())),
        ],
    };
    Part::Row(Row {
        id: format!("task-{first}"),
        title: plain(&t.task.title, 200),
        detail: t.task.due.map(|d| day_name(d, today)),
        check: Some(Check { on: t.done, action: Action::with("tick_task", which) }),
        // What is done is only there to take the tick back.
        edit: (!t.done && t.task.whole()).then_some(edit),
        ..Row::default()
    })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_does_not_fit_is_left_out_from_there_on() {
        let all = ["short", &"long".repeat(100), "short"].map(plain_note).to_vec();
        let mut parts = all.clone();
        assert!(!fit(&mut parts, 1000) && parts == all);
        assert!(fit(&mut parts, 300));
        assert_eq!(parts, all[..1]);
    }
}
