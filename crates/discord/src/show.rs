//! What the bar gets: a pill and two panels while there is a call, and a line in the menu.

use crate::call::{few, Call, Devices, Person};
use crate::engine::{Phase, State};
use mantel_protocol::item::*;
use mantel_protocol::json;

pub const PILL: &str = "call";
pub const PANEL: &str = "panel";
pub const DEVICES: &str = "devices";
/// More than anybody goes through by hand.
const MOST_ROWS: usize = 40;
/// Percent for a click.
const STEP: i64 = 10;

fn glyph(name: &str) -> Mark {
    Mark::Glyph(name.into())
}
fn text(text: impl Into<String>, role: TextRole) -> Part {
    Part::Text { text: text.into(), role }
}
fn button(label: &str, g: &str, role: ButtonRole, action: Action) -> Part {
    Part::Button { label: label.into(), icon: Some(glyph(g)), role, press: Press::Action(action) }
}

fn mute(s: &State) -> Part {
    let on = s.voice.is_muted();
    let (label, g, role) = if on { ("Unmute", "microphone-off", ButtonRole::Primary) } else { ("Mute", "microphone", ButtonRole::Normal) };
    button(label, g, role, Action::with("mute", json!({ "value": !on })))
}
fn deafen(s: &State) -> Part {
    let on = s.voice.deaf;
    let (label, role) = if on { ("Undeafen", ButtonRole::Primary) } else { ("Deafen", ButtonRole::Normal) };
    button(label, "headphones", role, Action::with("deafen", json!({ "value": !on })))
}
fn hang_up() -> Part {
    button("Hang up", "hang-up", ButtonRole::Danger, Action::new("hang_up"))
}

pub fn items(s: &State) -> Items {
    let mut all = Items::new();
    let title = match s.phase {
        Phase::NoClient | Phase::BadClient => "Set up Discord",
        Phase::SignedOut | Phase::Expired => "Sign in to Discord",
        Phase::Closed => "Discord shows no calls",
        Phase::In => "Discord",
    };
    let setup = !matches!(s.phase, Phase::Closed | Phase::In);
    all.insert("menu".into(), Item::MenuLine(MenuLine { title: title.into(), icon: Some(glyph("headphones")), action: Action::new("set_up"), setup }));
    let Some(call) = &s.call else { return all };
    let name = call.title(&s.me);

    let myself = call.person(&s.me);
    // Our own buttons say nothing about what the server does, and an open microphone that nobody hears must not look open.
    let barred = match myself {
        Some(p) if p.deaf_by_server => Some(("mute", "This server does not let you hear.")),
        Some(p) if p.by_server => Some(("microphone-off", "This server does not let you talk.")),
        _ => None,
    };
    let talkers = call.talkers();
    let (sign, about) = barred.unwrap_or((if call.direct { "person" } else { "sound" }, "Discord call"));
    let mut parts = vec![Part::Icon { mark: glyph(sign), label: Some(about.into()) }];
    if talkers.is_empty() {
        parts.push(text(name.clone(), TextRole::Body));
    } else {
        parts.push(Part::Dot { role: Tone::Good, label: "Talking".into() });
        parts.push(text(few(&talkers, 2), TextRole::Body));
    }
    if let Some(t) = call.since {
        parts.push(Part::Time { running: Running::Since(t), role: TextRole::Caption });
    }
    if s.may_change {
        parts.extend([mute(s), deafen(s)]);
    }
    parts.push(hang_up());
    let label = format!("Discord call: {name}");
    all.insert(PILL.into(), Item::Activity(Activity { label, parts, more: vec![], urgency: Urgency::Normal, open: Some(PANEL.into()), action: None }));

    let mut parts = if s.may_change { vec![mute(s), deafen(s)] } else { vec![] };
    parts.push(hang_up());
    if let Some((_, about)) = barred {
        parts.push(Part::Note { text: about.into(), role: Tone::Warning });
    }
    parts.extend(call.people.iter().take(MOST_ROWS).map(|p| row(s, call, p)));
    if call.people.len() > MOST_ROWS {
        parts.push(text(format!("{} more", call.people.len() - MOST_ROWS), TextRole::Caption));
    }
    let devices: Vec<_> = [choice("Microphone", "microphone", &s.voice.input), choice("Speakers", "speakers", &s.voice.output)].into_iter().flatten().collect();
    if s.may_change && !devices.is_empty() {
        parts.push(Part::Button { label: "Microphone and speakers".into(), icon: Some(glyph("settings")), role: ButtonRole::Normal, press: Press::Open(DEVICES.into()) });
        all.insert(DEVICES.into(), Item::Panel(Panel { title: "Microphone and speakers".into(), parts: devices }));
    }
    all.insert(PANEL.into(), Item::Panel(Panel { title: name, parts }));
    all
}

fn row(s: &State, call: &Call, p: &Person) -> Part {
    // The sign says how they are. In words for whoever cannot see it.
    let me = p.id == s.me;
    // For ourselves the settings count, as for the buttons. The list of people hears of it later.
    let (deaf, muted) = if me { (s.voice.deaf || p.deaf_by_server, s.voice.mute || p.by_server) } else { (p.deaf, p.muted) };
    let (sign, how) = match () {
        _ if deaf => ("mute", "Deafened"),
        _ if muted => ("microphone-off", "Muted"),
        _ => ("microphone", ""),
    };
    let mut parts = Vec::new();
    if call.is_talking(&p.id) {
        parts.push(Part::Dot { role: Tone::Good, label: "Talking".into() });
    } else if !how.is_empty() {
        parts.push(text(how, TextRole::Caption));
    }
    if !me && s.may_change {
        let by = |n: i64| Action::with("volume", json!({ "id": p.id, "by": n }));
        let volume = if p.silenced { 0 } else { p.volume };
        parts.push(button("Quieter", "minus", ButtonRole::Normal, by(-STEP)));
        parts.push(text(format!("{volume}%"), TextRole::Number));
        parts.push(button("Louder", "plus", ButtonRole::Normal, by(STEP)));
    }
    Part::Row(Row { id: p.id.clone(), title: p.name.clone(), detail: None, icon: Some(glyph(sign)), parts, action: None, ..Row::default() })
}

fn choice(label: &str, command: &str, d: &Devices) -> Option<Part> {
    let options: Vec<_> = d.all.iter().map(|(id, name)| ChoiceOption { id: id.clone(), label: name.clone() }).collect();
    // One that is not in the list, such as a headset that was pulled out, is none of them.
    d.all.iter().any(|x| x.0 == d.chosen).then(|| Part::Choice { label: label.into(), options, chosen: d.chosen.clone(), action: Action::new(command) })
}
