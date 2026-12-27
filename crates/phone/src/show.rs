//! What the bar gets: one island, one panel, and a notice for each notification of the phone.

use crate::desk::Held;
use crate::engine::Inner;
use crate::places::{link_in, of_app, whose};
use crate::talk::{CLIP, RING};
use crate::tls::Fail;
use crate::when::clock;
use mantel_protocol::item::*;
use mantel_protocol::json;

pub const ISLAND: &str = "island";
pub const PANEL: &str = "panel";
/// The phone sends up to a thousand. A hundred of these have to fit into the items, in any script; the newest get more if there is room.
const LETTERS: usize = 300;
/// What all notices may take together, in bytes. The rest of the items is small.
const MOST: usize = MAX_ITEMS_BYTES - 16 * 1024;

fn glyph(name: &str) -> Option<Mark> {
    Some(Mark::Glyph(name.into()))
}
fn button(label: &str, role: ButtonRole, command: &str) -> Part {
    Part::Button { label: label.into(), icon: None, role, press: Press::Action(Action::new(command)) }
}
fn cut(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((i, _)) => format!("{}\u{2026}", text[..i].trim_end()),
        None => text.into(),
    }
}

/// What it says: of a conversation the last two lines, if they are short enough to be read at a glance.
fn words(h: &Held) -> String {
    match &h.notice.lines[..] {
        [.., a, b] if a.chars().count() + b.chars().count() <= 90 && !a.contains('\n') && !b.contains('\n') => format!("{a}\n{b}"),
        _ => h.notice.text.trim().into(),
    }
}
/// The buttons of a notification, the one for an answer with the last lines of the conversation.
fn buttons(h: &Held) -> Vec<NoticeButton> {
    let one = |a: &crate::talk::Act| {
        let label = cut(a.label.trim(), 24);
        let lines = &h.notice.lines[h.notice.lines.len().saturating_sub(5)..];
        let field = a.text.then(|| NoticeField { id: a.id.clone(), label: label.clone(), lines: lines.iter().filter(|l| !l.trim().is_empty()).map(|l| cut(l, LETTERS)).collect() });
        let action = Action::with("answer", json!({ "id": h.notice.id, "act": a.id }));
        NoticeButton { icon: field.as_ref().and_then(|_| glyph("reply")), label, role: ButtonRole::Normal, action, field }
    };
    // An address in the text has a button of its own that says whose it is. It never takes the place of one of the app: whoever wrote the
    // text would decide that.
    let link = link_in(&h.notice.text).and_then(|l| Some((l, whose(l)?))).map(|(l, label)| NoticeButton {
        icon: glyph("link"),
        label,
        role: ButtonRole::Normal,
        action: Action::with("follow", json!({ "link": l })),
        field: None,
    });
    h.notice.acts.iter().filter(|a| !a.label.trim().is_empty()).map(one).chain(link).take(MAX_NOTICE_BUTTONS).collect()
}
/// Where a click leads. What we say ourselves is not on the phone, and an answer that was not sent would be lost with it.
fn leads(h: &Held) -> Option<Leads> {
    let n = &h.notice;
    let to = if n.id.starts_with("own-") { Vec::new() } else { of_app(&n.package, n.site.as_deref()) };
    // As after a tap on the phone. What cannot be dismissed there stays here, too.
    (!to.is_empty()).then_some(Leads { to, settles: !n.stays && n.dismissable })
}

pub fn notice(h: &Held) -> Notice {
    let n = &h.notice;
    let or = |a: &str, b: &str| if a.trim().is_empty() { b.to_string() } else { cut(a, 120) };
    let source = or(&n.app, "Phone");
    Notice {
        title: or(&n.title, &source),
        source,
        text: Some(cut(&words(h), LETTERS)).filter(|t| !t.is_empty()),
        icon: glyph("phone"),
        // The clock of a phone that has just started may be anywhere.
        time: n.time.max(100_000_000_000),
        group: n.group.clone(),
        show: if h.card { Show::Card } else { Show::History },
        buttons: Vec::new(),
        action: None,
        leads: leads(h),
        dismiss: Action::with("hide", json!({ "id": n.id })),
    }
}

pub fn items(s: &Inner, now: u64) -> Items {
    let mut all = Items::new();
    let mut notes: Vec<&str> = Vec::new();
    let mut parts = Vec::new();
    let label;
    match &s.kept.phone {
        None => {
            label = "Phone, not paired";
            parts.push(button("Pair", ButtonRole::Primary, "pair"));
        }
        Some(p) => {
            let up = s.desk.up;
            label = if up { "Phone, connected" } else { "Phone, not connected" };
            let detail = match s.last {
                _ if up => "Connected".into(),
                Some(t) => format!("Last seen {}", clock(t)),
                None => "Not connected".into(),
            };
            parts.push(Part::Row(Row {
                id: "phone".into(),
                title: if p.name.trim().is_empty() { "Phone".into() } else { p.name.clone() },
                detail: Some(detail),
                icon: glyph("phone"),
                ..Row::default()
            }));
            match s.trouble {
                _ if up => {}
                Some(Fail::Refused) => notes.push("The phone does not know this PC any more, or has another version of the app."),
                Some(Fail::Stranger) => notes.push("Another device answers at the address of the phone."),
                _ => {}
            }
            if up && s.desk.access == Some(false) {
                notes.push("On the phone, Mantel may not read notifications.");
            }
            if up && s.desk.unrestricted == Some(false) {
                notes.push("On the phone, Mantel may not work in the background.");
            }
            if s.desk.no_test {
                notes.push("On the phone, Mantel may not post notifications for a test.");
            }
            parts.extend(notes.iter().map(|n| Part::Note { text: (*n).into(), role: Tone::Warning }));
            if !up {
                parts.push(button("Try now", ButtonRole::Normal, "connect"));
            }
            if s.desk.can(RING) {
                if s.desk.ringing {
                    let stop = button("Stop", ButtonRole::Primary, "stop_ring");
                    parts.push(Part::Row(Row { id: "ring".into(), title: "The phone rings".into(), icon: glyph("bell"), parts: vec![stop], ..Row::default() }));
                } else {
                    parts.push(button("Ring", ButtonRole::Normal, "ring"));
                }
            }
            if s.desk.can(CLIP) {
                parts.push(button("Copy to phone", ButtonRole::Normal, "send_clip"));
            }
            match s.desk.test.filter(|t| t.until > now) {
                Some(t) => {
                    let stop = button("Stop", ButtonRole::Normal, "stop_test");
                    parts.push(Part::Row(Row { id: "test".into(), title: format!("Test until {}", clock(t.until)), icon: glyph("timer"), parts: vec![stop], ..Row::default() }));
                }
                None if up => parts.push(button("Test overnight", ButtonRole::Normal, "test")),
                None => {}
            }
            if s.trouble == Some(Fail::Refused) && !up {
                parts.push(button("Pair again", ButtonRole::Primary, "pair"));
            }
            parts.push(button("Forget", ButtonRole::Danger, "forget"));
        }
    }
    let sign = if notes.is_empty() { "phone" } else { "warning" };
    let mark = Part::Icon { mark: Mark::Glyph(sign.into()), label: Some(label.into()) };
    all.insert(ISLAND.into(), Item::Island(Island { label: "Phone".into(), parts: vec![mark], open: Some(PANEL.into()), action: None }));
    all.insert(PANEL.into(), Item::Panel(Panel { title: "Phone".into(), parts }));

    let mut held: Vec<&Held> = s.desk.notices().filter(|h| !(s.no_gmail && h.notice.package == "com.google.android.gm")).collect();
    held.sort_by_key(|h| std::cmp::Reverse(h.notice.time));
    let mut shown: Vec<(&Held, Notice)> = held.into_iter().take(MAX_NOTICES).map(|h| (h, notice(h))).collect();
    let size = |v: &dyn Fn() -> serde_json::Result<Vec<u8>>| v().map_or(0, |b| b.len() + 200);
    let mut room = MOST.saturating_sub(shown.iter().map(|(_, n)| size(&|| serde_json::to_vec(n))).sum());
    // The newest first: they are the ones to be answered.
    for (h, n) in &mut shown {
        let b = buttons(h);
        let needs = size(&|| serde_json::to_vec(&b));
        if !b.is_empty() && needs <= room {
            room -= needs;
            n.buttons = b;
        }
    }
    // Then all of a long text, for when somebody opens it up.
    for (h, n) in &mut shown {
        let whole = Some(words(h));
        let of = |t: &Option<String>| size(&|| serde_json::to_vec(t));
        let more = of(&whole).saturating_sub(of(&n.text));
        if more > 0 && more <= room {
            room -= more;
            n.text = whole;
        }
    }
    all.extend(shown.into_iter().map(|(h, n)| (format!("n-{}", h.notice.id), Item::Notice(n))));
    all
}
