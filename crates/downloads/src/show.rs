//! What the bar gets: a ring while something loads, a panel with all of it, and a notice for what is over.
use crate::book::{Book, Load, Source, State};
use mantel_protocol::item::*;
use mantel_protocol::json;

pub const RING: &str = "ring";
pub const PANEL: &str = "panel";
/// How many the panel shows.
const MOST: usize = 25;

pub fn size(bytes: u64) -> String {
    let (mut n, mut unit) = (bytes as f64, "bytes");
    for next in ["KB", "MB", "GB", "TB"] {
        if n < 1000.0 {
            break;
        }
        (n, unit) = (n / 1000.0, next);
    }
    match unit {
        "bytes" => format!("{bytes} bytes"),
        _ if n < 9.95 => format!("{n:.1} {unit}"),
        _ => format!("{n:.0} {unit}"),
    }
}
/// Never more exact than it can be known.
pub fn left(seconds: f64) -> Option<String> {
    let s = seconds.ceil().max(1.0);
    Some(match s {
        s if s < 60.0 => format!("{s:.0} s left"),
        s if s < 3600.0 => format!("{:.0} min left", (s / 60.0).ceil()),
        s if s < 86_400.0 => {
            let m = (s / 60.0).ceil() as u64;
            format!("{} h {} min left", m / 60, m % 60)
        }
        // Days: it stands still, or nearly.
        _ => return None,
    })
}
fn detail(l: &Load) -> String {
    let n = &l.news;
    let far = l.share().map_or_else(|| size(n.got), |s| format!("{}%", (s * 100.0).floor()));
    let words = match n.state {
        State::Running if n.all.is_some_and(|a| n.got >= a) => vec![Some("Nearly done".to_string())],
        State::Running => vec![Some(far), l.speed.filter(|s| *s >= 1.0).map(|s| format!("{}/s", size(s as u64))), l.left().and_then(left)],
        State::Paused => vec![Some(far), Some("Paused".into())],
        State::Asks => vec![Some("The browser has a question".into())],
        State::Done => vec![Some("Finished".into()), (n.got > 0).then(|| size(n.got))],
        State::Failed => vec![Some("Not finished".into()), (n.got > 0).then_some(far)],
    };
    words.into_iter().flatten().collect::<Vec<_>>().join(", ")
}

fn glyph(g: &str) -> Option<Mark> {
    Some(Mark::Glyph(g.into()))
}
fn act(command: &str, id: u64) -> Action {
    Action::with(command, json!({ "id": id }))
}
fn row(l: &Load) -> Part {
    let n = &l.news;
    let button = |label: &str, icon: &str, command: &str| Part::Button { label: label.into(), icon: glyph(icon), role: ButtonRole::Normal, press: Press::Action(act(command, l.id)) };
    let ring = || Part::Ring { level: l.share().map_or(Level::Unknown, Level::Share), label: "Progress".into() };
    let mut parts = vec![];
    match (n.source, n.state) {
        (Source::Steam(_), State::Running | State::Paused) => parts.push(ring()),
        (Source::Browser(..), State::Running) => parts.extend([ring(), button("Pause", "pause", "pause"), button("Cancel", "close", "cancel")]),
        (Source::Browser(..), State::Paused) => parts.extend([ring(), button("Go on", "play", "resume"), button("Cancel", "close", "cancel")]),
        (_, State::Asks) => parts.push(button("Cancel", "close", "cancel")),
        (Source::Browser(..), State::Done) => parts.push(button("Show in folder", "folder", "show")),
        (_, State::Failed) if n.more => parts.push(button("Go on", "refresh", "resume")),
        _ => {}
    }
    let action = match (n.source, n.state) {
        (Source::Steam(_), _) => Some(act("show", l.id)),
        (_, State::Done) => Some(act("open", l.id)),
        _ => None,
    };
    Part::Row(Row {
        id: l.id.to_string(),
        title: n.name.clone(),
        detail: Some(detail(l)),
        icon: glyph(if matches!(n.source, Source::Steam(_)) { "download" } else { "file" }),
        parts,
        action,
        ..Row::default()
    })
}
fn notice(l: &Load, time: u64) -> Notice {
    let n = &l.news;
    let button = |label: &str, icon: &str, command: &str| NoticeButton { label: label.into(), icon: glyph(icon), role: ButtonRole::Normal, action: act(command, l.id), field: None };
    let steam = matches!(n.source, Source::Steam(_));
    let buttons = match n.state {
        State::Done if steam => vec![button("Show in Steam", "open", "show")],
        State::Done => vec![button("Open", "open", "open"), button("Show in folder", "folder", "show")],
        _ if n.more => vec![button("Go on", "refresh", "resume")],
        _ => vec![],
    };
    Notice {
        source: "Downloads".into(),
        title: n.name.clone(),
        text: Some(detail(l)),
        icon: glyph(if n.state == State::Done { "download" } else { "warning" }),
        time,
        group: Some("downloads".into()),
        show: Show::Card,
        action: (n.state == State::Done).then(|| act(if steam { "show" } else { "open" }, l.id)),
        buttons,
        leads: None,
        dismiss: act("hide", l.id),
    }
}

/// `offer`: the person has not yet allowed the browser to tell.
pub fn items(b: &Book, offer: bool) -> Items {
    let mut out = Items::new();
    let count = b.under_way().count();
    if count > 0 {
        let still = b.under_way().all(|l| l.news.state != State::Running);
        let mut parts = vec![
            Part::Icon { mark: Mark::Glyph(if still { "pause" } else { "download" }.into()), label: Some(if still { "Paused" } else { "Loading" }.into()) },
            Part::Ring { level: b.share().map_or(Level::Unknown, |s| Level::Share((s * 200.0).round() / 200.0)), label: "Downloads".into() },
        ];
        if count > 1 {
            parts.push(Part::Text { text: count.to_string(), role: TextRole::Number });
        }
        out.insert(RING.into(), Item::Island(Island { label: "Downloads".into(), parts, open: Some(PANEL.into()), action: None }));
    }
    // The newest first, and above all what is not done.
    let mut rows: Vec<&Load> = b.all.iter().rev().filter(|l| l.listed).collect();
    rows.sort_by_key(|l| l.news.state.over());
    if !rows.is_empty() || b.looking {
        let more = rows.len().saturating_sub(MOST);
        let mut parts: Vec<Part> = rows.into_iter().take(MOST).map(row).collect();
        if more > 0 {
            parts.push(Part::Text { text: format!("{more} more"), role: TextRole::Caption });
        }
        if parts.is_empty() {
            parts.push(Part::Text { text: "Nothing is loading".into(), role: TextRole::Caption });
        }
        out.insert(PANEL.into(), Item::Panel(Panel { title: "Downloads".into(), parts }));
    }
    for l in &b.all {
        if let Some(time) = l.told {
            out.insert(format!("over-{}", l.id), Item::Notice(notice(l, time)));
        }
    }
    if offer {
        out.insert("setup".into(), Item::MenuLine(MenuLine { title: "Show downloads of the browser".into(), icon: glyph("download"), action: Action::new("setup"), setup: true }));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::News;
    use mantel_protocol::Manifest;

    #[test]
    fn numbers_are_short() {
        assert_eq!([0, 999, 1500, 312_400_000, 1_250_000_000].map(size), ["0 bytes", "999 bytes", "1.5 KB", "312 MB", "1.2 GB"]);
        assert_eq!([0.2, 42.0, 61.0, 7_300.0, 200_000.0].map(left), [Some("1 s left".into()), Some("42 s left".into()), Some("2 min left".into()), Some("2 h 2 min left".into()), None]);
    }
    #[test]
    fn whatever_there_is_the_bar_can_show_it() {
        let (manifest, found) = Manifest::read(crate::module::MANIFEST).unwrap();
        assert!(found.is_empty(), "{found:?}");
        let mut b = Book::new(1000);
        assert!(items(&b, false).is_empty());
        assert_eq!(items(&b, true).keys().collect::<Vec<_>>(), ["setup"]);
        let news = |i, state| News {
            source: if i % 2 == 0 { Source::Steam(i) } else { Source::Browser(1, i.into()) },
            name: format!("Harbour {i}.zip"),
            path: None,
            got: 250,
            all: (i % 3 > 0).then_some(1000),
            state,
            more: i % 5 == 0,
        };
        let all = [State::Running, State::Paused, State::Asks, State::Done, State::Failed];
        for i in 0..60 {
            b.one(news(i, all[i as usize % 7 % 5]), 1_790_000_000_000 + i as u64);
        }
        let shown = items(&b, true);
        assert!(check(&shown, &manifest).is_empty(), "{:?}", check(&shown, &manifest));
        let Item::Panel(p) = &shown[PANEL] else { panic!() };
        assert_eq!(p.parts.len(), MOST + 1);
        // All is done, and the person looks at the panel: it stays until they leave.
        b.look(true);
        for i in 0..60 {
            b.one(news(i, State::Done), 3000);
        }
        let shown = items(&b, false);
        assert_eq!(shown.keys().collect::<Vec<_>>(), [PANEL]);
        b.look(false);
        assert!(items(&b, false).is_empty());
    }
    #[test]
    fn a_row_says_how_far_it_is() {
        let mut b = Book::new(0);
        let mut n = News { source: Source::Browser(1, 1), name: "Harbour.zip".into(), path: None, got: 0, all: Some(100_000_000), state: State::Running, more: false };
        b.one(n.clone(), 0);
        n.got = 25_000_000;
        b.one(n.clone(), 3000);
        assert_eq!(detail(&b.all[0]), "25%, 8.3 MB/s, 9 s left");
        n.state = State::Paused;
        b.one(n.clone(), 4000);
        assert_eq!(detail(&b.all[0]), "25%, Paused");
        (n.state, n.got) = (State::Done, 100_000_000);
        b.one(n, 5000);
        assert_eq!(detail(&b.all[0]), "Finished, 100 MB");
    }
}
