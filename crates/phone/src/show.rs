//! What the bar gets: one island, one panel, and a notice for each notification of the phone.

use crate::desk::Held;
use crate::engine::Inner;
use crate::parcels::{Batch, Way};
use crate::places::{link_in, of_app, whose};
use crate::talk::{Why, CLIP, RING};
use crate::tls::Fail;
use crate::when::clock;
use mantel_protocol::files::on_drive;
use mantel_protocol::item::*;
use mantel_protocol::json;
use std::path::Path;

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

fn files(n: usize) -> String {
    if n == 1 { "1 file".into() } else { format!("{n} files") }
}
/// Files that are on their way, as a pill.
fn activity(b: &Batch) -> Activity {
    let (sign, label) = match b.way {
        Way::In => ("download", "From the phone"),
        Way::Out => ("upload", "To the phone"),
    };
    let what = if b.count == 1 { cut(&b.name, 60) } else { format!("{} of {}", (b.done + 1).min(b.count), files(b.count)) };
    let progress = Part::Progress { level: b.share().map_or(Level::default(), Level::Share), label: label.into() };
    let stop = Part::Button { label: "Cancel".into(), icon: None, role: ButtonRole::Normal, press: Press::Action(Action::with("stop_files", json!({ "way": b.way.word() }))) };
    let icon = Part::Icon { mark: Mark::Glyph(sign.into()), label: Some(label.into()) };
    let text = Part::Text { text: what, role: TextRole::default() };
    Activity { label: label.into(), parts: vec![icon, progress.clone()], more: vec![text, progress, stop], urgency: Urgency::default(), open: None, action: None }
}
fn because(why: Why) -> &'static str {
    match why {
        Why::Away => "The connection broke.",
        Why::Busy => "The phone is busy.",
        Why::Full => "There is no room.",
        Why::Gone => "The file is not there any more.",
        Why::Large => "The file is too large.",
        Why::Stopped => "Stopped.",
        Why::Off | Why::Failed => "It did not work.",
    }
}
/// How files went. None: somebody has stopped it before anything came of it, and knows that.
fn outcome(b: &Batch) -> Option<Notice> {
    if b.done == 0 && matches!(b.trouble, None | Some(Why::Stopped)) {
        return None;
    }
    let (came, not) = match b.way {
        Way::In => ("From the phone", "Not received"),
        Way::Out => ("Sent to the phone", "Not sent"),
    };
    let text = match b.trouble {
        None => came.into(),
        Some(why) if b.done == 0 => format!("{not}. {}", because(why)),
        Some(why) => format!("{came}: {} of {}. {}", b.done, b.count, because(why)),
    };
    let path = b.path.as_deref().filter(|_| b.way == Way::In);
    let act = |label: &str, icon: &str, command: &str| NoticeButton {
        label: label.into(),
        icon: glyph(icon),
        role: ButtonRole::Normal,
        action: Action::with(command, json!({ "id": b.id })),
        field: None,
    };
    let open = path.filter(|_| b.done == 1).map(|_| act("Open", "open", "open"));
    Some(Notice {
        source: "Phone".into(),
        title: if b.count == 1 || b.done == 1 { cut(&b.name, 120) } else { files(if b.done > 0 { b.done } else { b.count }) },
        text: Some(text),
        icon: path.filter(|p| b.done == 1 && b.bytes < 30_000_000 && shows(p)).map(|p| Mark::Picture(p.display().to_string())).or_else(|| glyph(if b.trouble.is_some() { "warning" } else { "phone" })),
        time: b.over.unwrap_or_default(),
        group: None,
        show: Show::Card,
        buttons: open.into_iter().chain(path.map(|_| act("Show in folder", "folder", "show"))).collect(),
        action: None,
        leads: None,
        dismiss: Action::with("hide", json!({ "id": b.id })),
    })
}
/// Whether the bar can draw it.
fn shows(p: &Path) -> bool {
    let ending = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    on_drive(p) && p.as_os_str().len() < 500 && ["jpg", "jpeg", "png", "webp", "gif", "bmp"].contains(&ending.as_str())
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

    for (busy, b) in s.desk.parcels.batches() {
        if !busy {
            all.extend(outcome(b).map(|n| (format!("n-{}", b.id), Item::Notice(n))));
        } else if b.shown {
            all.insert(format!("files-{}", b.way.word()), Item::Activity(activity(b)));
        }
    }
    let ours = all.values().filter(|i| matches!(i, Item::Notice(_))).count();

    let mut held: Vec<&Held> = s.desk.notices().filter(|h| !(s.no_gmail && h.notice.package == "com.google.android.gm")).collect();
    held.sort_by_key(|h| std::cmp::Reverse(h.notice.time));
    let mut shown: Vec<(&Held, Notice)> = held.into_iter().take(MAX_NOTICES - ours).map(|h| (h, notice(h))).collect();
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
