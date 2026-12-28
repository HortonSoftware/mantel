//! What the bar gets: a button with its panel, a pill while something goes over, and a notice when it is over.

use crate::post::{Done, Face, Going, Phase};
use mantel_protocol::item::*;
use mantel_protocol::{json, Value};

pub const PANEL: &str = "panel";
/// How many of those that are over the panel shows.
const LAST: usize = 3;

pub fn size(bytes: u64) -> String {
    let (mut n, mut unit) = (bytes as f64, "bytes");
    for next in ["KB", "MB", "GB", "TB"] {
        if n < 1000.0 {
            break;
        }
        (n, unit) = (n / 1000.0, next);
    }
    match unit {
        "bytes" if bytes == 1 => "1 byte".into(),
        "bytes" => format!("{bytes} bytes"),
        _ if n < 9.95 => format!("{n:.1} {unit}"),
        _ => format!("{n:.0} {unit}"),
    }
}
pub fn detail(g: &Going) -> String {
    match g.files {
        Some(1) => format!("1 file, {}", size(g.bytes)),
        Some(n) => format!("{n} files, {}", size(g.bytes)),
        None => size(g.bytes),
    }
}
/// What there is to know besides the name. None: the rest says it.
pub fn state(g: &Going, sending: bool) -> Option<String> {
    Some(match (&g.phase, sending) {
        (Phase::Starting, true) => "Getting ready".into(),
        (Phase::Starting, false) => "Looking for the other side".into(),
        (Phase::Waiting(_), _) => "Waiting for the other side".into(),
        (Phase::Asking, true) => "The other side is asked".into(),
        (Phase::Asking, false) => return None,
        (Phase::Joining, _) => "Connecting".into(),
        (Phase::Moving(n, all), _) => format!("{} of {}", size(*n), size(*all)),
        (Phase::Last, true) => "The other side is saving it".into(),
        (Phase::Last, false) => "Saving".into(),
    })
}
/// None: it is not moving yet, or not any more.
pub fn share(g: &Going) -> Option<f64> {
    match g.phase {
        Phase::Moving(n, all) if all > 0 => Some((n as f64 / all as f64).clamp(0.0, 1.0)),
        _ => None,
    }
}

fn glyph(g: &str) -> Option<Mark> {
    Some(Mark::Glyph(g.into()))
}
fn text(text: impl Into<String>, role: TextRole) -> Part {
    Part::Text { text: text.into(), role }
}
fn button(label: &str, icon: &str, role: ButtonRole, action: Action) -> Part {
    Part::Button { label: label.into(), icon: glyph(icon), role, press: Press::Action(action) }
}
fn cancel(what: &str) -> Part {
    button("Cancel", "close", ButtonRole::Normal, Action::with("cancel", json!({ "what": what })))
}
fn answers() -> [Part; 2] {
    [button("Save", "download", ButtonRole::Primary, Action::new("accept")), button("No", "close", ButtonRole::Normal, Action::new("refuse"))]
}
fn progress(g: &Going, label: &str) -> Part {
    Part::Progress { level: share(g).map_or(Level::Unknown, Level::Share), label: label.into() }
}
fn copy() -> Part {
    button("Copy", "copy", ButtonRole::Normal, Action::new("copy_code"))
}

/// All about one that is under way, for the panel and for the pill when it is grown.
fn whole(g: &Going, sending: bool) -> Vec<Part> {
    let mut all = vec![];
    if !g.name.is_empty() {
        all.push(text(&g.name, TextRole::Heading));
    }
    match &g.phase {
        Phase::Waiting(code) => all.extend([text(code, TextRole::Title), text("Waiting for the other side", TextRole::Caption), copy()]),
        Phase::Asking if !sending => {
            all.push(text(detail(g), TextRole::Caption));
            all.extend(answers());
            return all;
        }
        _ => all.extend([progress(g, if sending { "Sending" } else { "Receiving" }), text(state(g, sending).unwrap_or_default(), TextRole::Caption)]),
    }
    all.push(cancel(if sending { "send" } else { "receive" }));
    all
}
fn activity(g: &Going, sending: bool) -> Activity {
    let label = if sending { "Sending" } else { "Receiving" };
    let icon = Part::Icon { mark: Mark::Glyph(if sending { "upload" } else { "download" }.into()), label: Some(label.into()) };
    let asked = !sending && g.phase == Phase::Asking;
    let second = match &g.phase {
        Phase::Waiting(code) => text(code, TextRole::Body),
        Phase::Asking if asked => text(&g.name, TextRole::Body),
        _ => progress(g, label),
    };
    Activity { label: label.into(), parts: vec![icon, second], more: whole(g, sending), urgency: if asked { Urgency::High } else { Urgency::Normal }, open: Some(PANEL.into()), action: None }
}

fn of(command: &str, d: &Done) -> Action {
    Action::with(command, json!({ "id": d.id }))
}
fn title(d: &Done) -> &str {
    if d.name.is_empty() {
        "Nothing was received"
    } else {
        &d.name
    }
}
pub fn outcome(d: &Done) -> String {
    match &d.result {
        Ok(_) if d.sent => format!("Sent, {}", size(d.bytes)),
        Ok(_) => format!("Received, {}", size(d.bytes)),
        Err(why) => why.clone(),
    }
}
fn mark(d: &Done) -> Option<Mark> {
    glyph(match (&d.result, d.sent) {
        (Err(_), _) => "error",
        (_, true) => "upload",
        (_, false) => "download",
    })
}
fn notice(d: &Done) -> Notice {
    let there = d.result.as_ref().is_ok_and(Option::is_some);
    let show = NoticeButton { label: "Show in folder".into(), icon: glyph("folder"), role: ButtonRole::Normal, action: of("show", d), field: None };
    Notice {
        source: "Send Files".into(),
        title: title(d).into(),
        text: Some(outcome(d)),
        icon: mark(d),
        time: d.id,
        group: None,
        show: Show::Card,
        buttons: if there { vec![show] } else { vec![] },
        action: there.then(|| of("show", d)),
        leads: None,
        dismiss: of("hide", d),
    }
}
fn row(d: &Done) -> Part {
    let there = d.result.as_ref().is_ok_and(Option::is_some);
    let show = button("Show in folder", "folder", ButtonRole::Normal, of("show", d));
    Part::Row(Row { id: d.id.to_string(), title: title(d).into(), detail: Some(outcome(d)), icon: mark(d), parts: if there { vec![show] } else { vec![] }, action: None, ..Row::default() })
}

pub fn items(f: &Face) -> Items {
    let mut out = Items::new();
    let mut parts = vec![];
    let open = |label: &str, icon: &str, page: &str, role| button(label, icon, role, Action::with("open", json!({ "page": page })));
    match &f.out {
        Some(g) => {
            out.insert("sending".into(), Item::Activity(activity(g, true)));
            parts.extend(whole(g, true));
        }
        None => parts.push(open("Send", "upload", "send", ButtonRole::Primary)),
    }
    match &f.inn {
        Some(g) => {
            out.insert("receiving".into(), Item::Activity(activity(g, false)));
            parts.extend(whole(g, false));
        }
        None => parts.push(open("Receive", "download", "receive", ButtonRole::Normal)),
    }
    parts.extend(f.done.iter().take(LAST).map(row));
    let icon = Part::Icon { mark: Mark::Glyph("send".into()), label: Some("Send Files".into()) };
    out.insert("island".into(), Item::Island(Island { label: "Send Files".into(), parts: vec![icon], open: Some(PANEL.into()), action: None }));
    out.insert(PANEL.into(), Item::Panel(Panel { title: "Send Files".into(), parts }));
    out.extend(f.done.iter().map(|d| (format!("done-{}", d.id), Item::Notice(notice(d)))));
    out
}
pub fn value(f: &Face) -> Value {
    serde_json::to_value(items(f)).unwrap_or_default()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use mantel_protocol::Manifest;

    fn going(name: &str, files: Option<u64>, phase: Phase) -> Going {
        Going { name: name.into(), bytes: 3_400_000, files, phase }
    }

    #[test]
    fn sizes_are_short() {
        for (n, s) in
            [(0, "0 bytes"), (1, "1 byte"), (999, "999 bytes"), (1000, "1.0 KB"), (9_949, "9.9 KB"), (9_960, "10 KB"), (3_400_000, "3.4 MB"), (52_000_000_000, "52 GB"), (u64::MAX, "18446744 TB")]
        {
            assert_eq!(size(n), s);
        }
    }
    #[test]
    fn the_items_fit_the_manifest() {
        let (manifest, found) = Manifest::read(crate::module::MANIFEST).unwrap();
        assert!(found.is_empty(), "{found:?}");
        let done = |id: u64, sent, result| Done { id: 1_798_300_000_000 + id, sent, name: "harbour.jpg".into(), bytes: 3_400_000, result };
        let mut faces =
            vec![Face { done: vec![done(3, false, Ok(Some(r"C:\made up\harbour.jpg".into()))), done(2, true, Ok(None)), done(1, true, Err("The connection was lost.".into()))], ..Face::default() }];
        for p in [Phase::Starting, Phase::Waiting("7-guitarist-revenge".into()), Phase::Asking, Phase::Joining, Phase::Moving(5, 10), Phase::Moving(0, 0), Phase::Last] {
            faces.push(Face { out: Some(going("harbour.jpg", None, p.clone())), inn: Some(going("trip", Some(12), p)), done: vec![] });
        }
        faces.push(Face { inn: Some(Going { name: String::new(), bytes: 0, files: None, phase: Phase::Starting }), ..Face::default() });
        for f in &faces {
            let found = check(&items(f), &manifest);
            assert!(found.is_empty(), "{f:?}: {found:?}");
        }
        let all = |f: &Face| value(f).to_string();
        // Only something that waits for an answer may bring the bar out.
        assert_eq!(faces.iter().filter(|f| all(f).contains(r#""urgency":"high""#)).count(), 1);
        assert!(all(&faces[2]).contains("7-guitarist-revenge") && all(&faces[3]).contains("accept"));
        assert_eq!(all(&faces[0]).matches(r#""command":"show""#).count(), 3);
    }
}
