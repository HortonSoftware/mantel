//! What modules show, in the bar's own style. They only say what there is; every size and colour is chosen here.
//! `inline` lays parts out in a line, for islands, the pill and the ends of rows; `tall` below each other, for panels,
//! tabs and the grown pill.
use super::bar::{percent, Flow};
use crate::paper::{Key, Sheet, Stage, ROOM};
use crate::state::*;
use crate::ui::*;
use mantel_protocol::glyph::find as glyph;
use mantel_protocol::message::ItemRef;
use smooth_compose::painter::Shared;
use smooth_compose::{Align, TextStyle};
use smooth_core::color::{Color, Palette};
use smooth_core::date::Date;
use smooth_core::ext::item::*;
use smooth_core::ext::{heights, share, time, words, Ask};
use smooth_core::i18n::{day_name, long_date, month_year, tr, weekday_short};
use smooth_core::{rect, Rect};

const W: f32 = 372.0;
const PAD: f32 = 18.0;
/// A panel with sections: its height, whatever is in it, and its width where they stand below each other.
const TALL: f32 = 600.0;
const NARROW: f32 = 460.0;
/// The gap between sections, the line with the title of one, and the space around what it holds.
const BESIDE: f32 = 12.0;
const NAMED: f32 = 44.0;
const EDGE: f32 = 8.0;
/// Of prose: its letters and its lines.
const PROSE: f32 = 13.5;
const PROSE_LINE: f32 = 21.0;
/// The gap between parts in a line, and between lines.
const GAP: f32 = 7.0;
/// The widest text in an island, in the pill and at the end of a row.
const IN_ISLAND: f32 = 160.0;
const IN_PILL: f32 = 230.0;
const IN_ROW: f32 = 110.0;
/// The part of the screen that all islands of modules together may take.
const SHARE: f32 = 0.3;
/// One island, whatever it holds, so that it leaves some of that to other modules.
const ONE_ISLAND: f32 = 280.0;
/// The whole pill, and the part of a narrow screen it may take. Status, Start and the apps have to stay in reach.
const WHOLE_PILL: f32 = 420.0;
const PILL_SHARE: f32 = 0.4;
/// Text that has to give way does not get narrower than this. Before that, something is left out.
const LEAST: f32 = 48.0;

/// Milliseconds since 1970, as modules count.
pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn tone(c: &Palette, t: Tone) -> Color {
    match t {
        Tone::Active => c.accent,
        Tone::Good => c.good,
        Tone::Warning => c.warn,
        Tone::Bad => c.bad,
        Tone::Neutral => c.faint,
    }
}

/// A picture for results and menus.
pub fn icon_of(m: Option<&Mark>) -> IconRef {
    match m {
        Some(Mark::Picture(p)) => IconRef::App(format!("{}{p}", crate::icons::MODULE)),
        Some(Mark::Glyph(n)) => IconRef::Glyph(glyph(n).unwrap_or(g::APPS)),
        None => IconRef::Glyph(g::APPS),
    }
}
/// `size`: of a glyph. A picture fills `r`.
fn mark(ui: &Ui, m: &Mark, r: Rect, size: f32, col: Color) {
    match m {
        Mark::Glyph(n) => match glyph(n) {
            Some(gl) => ui.p.icon(gl, r, size, col),
            None => ui.p.circle(r.cx(), r.cy(), size * 0.25, ui.c.dim),
        },
        Mark::Picture(p) if ui.p.sees(r) => match ui.st.icon(&format!("{}{p}", crate::icons::MODULE)) {
            Some(b) => ui.p.image(&b, r, r.h * 0.24, 1.0),
            None => ui.p.fill(r, r.h * 0.24, ui.c.track),
        },
        Mark::Picture(_) => {}
    }
}

/// The picture of a notice, as large as the icon of an app. Without one, the first letter of who it is from.
pub fn sender(ui: &Ui, n: &Notice, r: Rect) {
    match &n.icon {
        Some(m) => {
            if matches!(m, Mark::Glyph(_)) {
                ui.p.fill(r, r.h * 0.26, ui.c.track);
            }
            mark(ui, m, r, r.h * 0.5, ui.c.text);
        }
        None => letter(ui.p, &ui.c, &n.source, r),
    }
}
/// The buttons of a notice, from the left, together at most as wide as `most`.
pub fn notice_buttons(ui: &mut Ui, sh: &Shared, at: &ItemRef, n: &Notice, r: Rect, most: f32) {
    let c = ui.c;
    for (b, r) in n.buttons.iter().zip(button_places(sh, n, r, most)) {
        let (bg, fg) = match b.role {
            ButtonRole::Primary => (c.accent, c.on_accent),
            ButtonRole::Danger => (c.track, c.bad),
            ButtonRole::Normal => (c.track, c.text),
        };
        ui.p.fill(r, r.h / 2.0, bg);
        let mut inner = r.inset(12.0, 0.0);
        let label = whose(sh, &b.label, r.w - around(b));
        let chain = Mark::Glyph("link".into());
        if let Some(m) = b.icon.as_ref().or(label.is_empty().then_some(&chain)) {
            mark(ui, m, inner.cut_left(14.0).center(14.0, 14.0), 13.0, fg);
            inner.cut_left(6.0);
        }
        // A little more than was measured, or the last letter could become three dots.
        ui.text(&label, rect(inner.x, inner.y, inner.w + 2.0, inner.h), 12.5, 600, fg);
        let name = format!("{}: {}", b.label, n.title);
        let s = ui.spot(r, &name, r.h / 2.0, Act::Notice(at.clone(), Some(Ask::new(&at.module, &b.label, &b.action))));
        s.tip = (label != b.label).then(|| b.label.clone());
    }
}
/// What a button needs besides its words.
fn around(b: &NoticeButton) -> f32 {
    24.0 + if b.icon.is_some() { 20.0 } else { 0.0 }
}
/// A button with only a sign on it.
const BARE: f32 = 38.0;
fn website(label: &str) -> bool {
    smooth_core::ext::item::host(&format!("https://{label}")).is_some()
}
/// The name of a website loses only whole parts at its start, never one of those that say whose it is: a stranger may have chosen the
/// rest, and the end of one name can be another one. Empty: there is no room for as much as has to be there.
fn whose(sh: &Shared, label: &str, w: f32) -> String {
    let wide = |s: &str| sh.measure(s, 12.5, 600, None).0.ceil() > w + 0.5;
    if !website(label) || !wide(label) {
        return label.into();
    }
    shorter(label).into_iter().find(|s| !wide(s)).unwrap_or_default()
}
/// The longest first. Under endings such as `co.uk` it takes three parts to say whose it is.
fn shorter(name: &str) -> Vec<String> {
    let parts: Vec<&str> = name.split('.').collect();
    let least = if let [.., a, b] = parts[..] {
        if b.len() == 2 && a.len() <= 3 {
            3
        } else {
            2
        }
    } else {
        2
    };
    (1..=parts.len().saturating_sub(least)).map(|i| format!("\u{2026}.{}", parts[i..].join("."))).collect()
}
/// Where the buttons of a notice are, from the left edge of `r` on.
pub fn button_places(sh: &Shared, n: &Notice, r: Rect, most: f32) -> Vec<Rect> {
    let need = |b: &NoticeButton, label: &str| sh.measure(label, 12.5, 600, None).0.ceil() + around(b);
    let mut all: Vec<f32> = n.buttons.iter().map(|b| need(b, &b.label)).collect();
    let (count, mut left) = (all.len(), most - (all.len() as f32 - 1.0) * 6.0);
    // Whose website it is has to be read, so that takes its room first: up to half, or as much as it needs at least. Then from the left:
    // the first matters most.
    let site = n.buttons.iter().position(|b| website(&b.label)).filter(|_| count > 1);
    let order = site.into_iter().chain((0..count).filter(|i| Some(*i) != site));
    for (done, i) in order.enumerate() {
        let after = (count - done - 1) as f32;
        let fair = left / (after + 1.0);
        let most = match site {
            Some(s) if s == i => {
                let b = &n.buttons[i];
                let least = shorter(&b.label).last().map_or(all[i], |l| need(b, l));
                (left / 2.0).max(least).min(left - after * 58.0)
            }
            // The others need room for at least their icon and a letter.
            Some(_) => (left - after * 58.0).max(fair),
            // Without one all have the same right to it.
            None => (most - (count as f32 - 1.0) * 6.0) / count as f32,
        };
        if all[i] > most {
            let b = &n.buttons[i];
            all[i] = match whose(sh, &b.label, most - around(b)) {
                l if l.is_empty() => BARE.min(most),
                l if website(&b.label) => need(b, &l),
                _ => most,
            };
        }
        left -= all[i];
    }
    let mut x = r.x;
    let one = |w: f32| {
        let place = rect(x, r.y, w, r.h);
        x += w + 6.0;
        place
    };
    all.into_iter().map(one).collect()
}
/// What a click on it asks for, if it leads anywhere.
pub fn notice_ask(at: &ItemRef, n: &Notice) -> Option<Ask> {
    n.action.as_ref().map(|a| Ask::new(&at.module, &n.title, a))
}

/// What a click on an item does.
fn leads(st: &State, module: &str, label: &str, open: &Option<String>, action: &Option<Action>) -> Act {
    let panel = open.as_ref().map(|p| smooth_core::ext::at(module, p)).filter(|r| st.ext.panel(r).is_some());
    match (panel, action) {
        (Some(r), _) => Act::Toggle(What::Module(r)),
        (None, Some(a)) => Act::Ask(Ask::new(module, label, a)),
        (None, None) => Act::None,
    }
}
fn press(st: &State, module: &str, label: &str, p: &Press) -> Act {
    match p {
        Press::Action(a) => Act::Ask(Ask::new(module, label, a)),
        Press::Open(p) => leads(st, module, label, &Some(p.clone()), &None),
    }
}

/// Size and weight of text in a line, and whether it stands back.
fn face(role: TextRole, big: bool) -> (f32, u16, bool) {
    match role {
        TextRole::Title => (if big { 18.0 } else { 13.5 }, 600, false),
        TextRole::Heading => (13.0, 600, false),
        TextRole::Body => (13.0, 400, false),
        TextRole::Caption => (12.5, 400, true),
        TextRole::Number => (if big { 20.0 } else { 13.5 }, 600, false),
    }
}
/// The same with the widest digits, so that nothing moves while it counts.
fn widest(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_digit() { '8' } else { c }).collect()
}

struct Line<'a> {
    module: &'a str,
    /// Of what the parts belong to, for buttons in rows that all have the same name.
    of: &'a str,
    /// For one text.
    room: f32,
    /// For all parts together.
    most: f32,
    now: u64,
    big: bool,
}

/// The parts there is room for, and how wide a text among them may be. Text gets narrower first; then what is only to
/// be read is left out, from the end, and last what can be clicked.
fn fit<'p>(sh: &Shared, st: &State, parts: &'p [Part], l: &Line) -> (Vec<&'p Part>, f32) {
    let alone = |p: &Part| {
        let mut f = Flow::bare(sh, st, 0.0);
        one(&mut f, st, p, l, l.room);
        f.x
    };
    let mut all: Vec<_> =
        parts.iter().filter(|p| !matches!(p, Part::Row(_) | Part::Note { .. } | Part::Section(_) | Part::Field { .. } | Part::Prose { .. } | Part::Unknown)).map(|p| (p, alone(p))).collect();
    let wide = |all: &[(&Part, f32)], room: f32| all.iter().map(|(p, w)| GAP + if matches!(p, Part::Text { .. }) { w.min(room) } else { *w }).sum::<f32>() - GAP;
    while wide(&all, LEAST) > l.most && !all.is_empty() {
        let read = all.iter().rposition(|(p, _)| !matches!(p, Part::Button { .. } | Part::Switch { .. } | Part::Choice { .. } | Part::Day { .. }));
        all.remove(read.unwrap_or(all.len() - 1));
    }
    let mut room = l.room;
    while wide(&all, room) > l.most && room > LEAST {
        room = (room - 4.0).max(LEAST);
    }
    (all.into_iter().map(|x| x.0).collect(), room)
}
fn inline<'a>(f: &mut Flow<'_, 'a, '_>, st: &'a State, parts: &[Part], l: &Line) {
    let (parts, room) = fit(f.sh, st, parts, l);
    for (i, p) in parts.into_iter().enumerate() {
        if i > 0 {
            f.gap(GAP);
        }
        one(f, st, p, l, room);
    }
}
/// `room`: for a text.
fn one<'a>(f: &mut Flow<'_, 'a, '_>, st: &'a State, p: &Part, l: &Line, room: f32) {
    let c = f.c;
    let name = |label: &str| if l.of.is_empty() { label.to_string() } else { format!("{label}: {}", l.of) };
    match p {
        Part::Text { text, role } => {
            let (size, weight, dim) = face(*role, l.big);
            let like = if *role == TextRole::Number { widest(text) } else { text.clone() };
            let w = (f.sh.measure(text, size, weight, None).0.max(f.sh.measure(&like, size, weight, None).0).ceil() + 1.0).min(room);
            f.add(w, |ui, r| ui.text(text, r, size, weight, if dim { c.dim } else { c.text }));
        }
        Part::Time { running, role } => {
            let (size, weight, dim) = face(*role, l.big);
            let t = time(*running, l.now);
            f.sized(&t, &widest(&t), size, weight, if dim { c.dim } else { c.text });
        }
        Part::Icon { mark: m, .. } => {
            let picture = matches!(m, Mark::Picture(_));
            f.add(if picture { 24.0 } else { 17.0 }, |ui, r| mark(ui, m, if picture { r.center(24.0, 24.0) } else { r }, 15.0, c.text));
        }
        Part::Ring { level, .. } => {
            let v = share(*level, l.now);
            // Without a level it stays still: something that turns would keep the whole screen awake.
            f.add(22.0, |ui, r| ui.p.ring(r.cx(), r.cy(), 9.0, 2.8, v.unwrap_or(0.25), if v.is_some() { c.accent } else { c.dim }, c.track));
        }
        Part::Progress { level, .. } => {
            let v = share(*level, l.now);
            f.add(64.0, |ui, r| gauge(ui, rect(r.x, r.cy() - 2.5, r.w, 5.0), v));
        }
        Part::Chart { points, top, .. } => {
            let h = heights(points, *top);
            f.add(52.0, |ui, r| ui.p.chart(rect(r.x, r.cy() - 9.0, r.w, 18.0), &h, 1.6, c.accent, true));
        }
        Part::Dot { role, .. } => f.add(9.0, |ui, r| ui.p.circle(r.cx(), r.cy(), 4.0, tone(&c, *role))),
        Part::Button { label, icon, role, press: does } => {
            let act = press(st, l.module, &name(label), does);
            let bare = icon.is_some() && !l.big;
            let text = f.sh.measure(label, 12.5, 600, None).0.ceil().min(l.room);
            let w = if bare { 30.0 } else { text + 22.0 };
            f.add(w, |ui, r| {
                let r = r.center(w, if bare { 30.0 } else { 26.0 });
                let (bg, fg) = match role {
                    ButtonRole::Primary => (c.accent, c.on_accent),
                    ButtonRole::Danger => (c.track, c.bad),
                    ButtonRole::Normal => (c.track, c.text),
                };
                match icon.as_ref().filter(|_| bare) {
                    Some(m) => {
                        if *role == ButtonRole::Primary {
                            ui.p.fill(r, r.h / 2.0, bg);
                        }
                        mark(ui, m, r.center(16.0, 16.0), 14.0, if *role == ButtonRole::Normal { c.dim } else { fg })
                    }
                    None => {
                        ui.p.fill(r, r.h / 2.0, bg);
                        ui.center(label, r, 12.5, 600, fg);
                    }
                }
                let s = ui.spot(r, &name(label), r.h / 2.0, act);
                s.tip = bare.then(|| label.clone());
            });
        }
        Part::Switch { label, on, action } => {
            let act = Act::Ask(Ask::with(l.module, &name(label), action, (!on).into()));
            f.add(42.0, |ui, r| {
                ui.toggle(r.center(42.0, 26.0), 0.0, 13.0, *on, &name(label), act);
                if let Some(s) = ui.out.spots.last_mut() {
                    s.tip = Some(label.clone());
                }
            });
        }
        // There is no room for all of them, so a click goes on to the next.
        Part::Choice { label, options, chosen, action } => {
            let at = options.iter().position(|o| o.id == *chosen);
            let next = &options[at.map_or(0, |i| (i + 1) % options.len())];
            let act = Act::Ask(Ask::with(l.module, &name(label), action, next.id.clone().into()));
            let shown = at.map_or("–", |i| options[i].label.as_str());
            let w = f.sh.measure(shown, 12.5, 600, None).0.ceil().min(l.room) + 22.0;
            f.add(w, |ui, r| {
                let r = r.center(w, 26.0);
                ui.p.fill(r, 13.0, c.track);
                ui.center(shown, r, 12.5, 600, c.text);
                let s = ui.spot(r, &name(label), 13.0, act);
                s.detail = shown.into();
                s.tip = Some(label.clone());
            });
        }
        // Only this one shows which day it is; the month to choose from opens below.
        Part::Day { label, day, action } => {
            let key = day_key(l.module, action);
            let today = st.today();
            let on = day.as_ref().and_then(|d| Date::parse(d));
            let shown = on.map_or(label.clone(), |d| day_name(d, today));
            let open = st.picking.is_some_and(|p| p.day == key);
            let act = Act::Pick((!open).then_some(Picking { day: key, month: on.unwrap_or(today) }));
            let w = f.sh.measure(&shown, 12.5, 600, None).0.ceil().min(l.room) + 41.0;
            f.add(w, |ui, r| {
                let r = r.center(w, 26.0);
                ui.p.fill(r, 13.0, if open { c.raised } else { c.track });
                ui.p.icon(g::CALENDAR, rect(r.x + 10.0, r.y, 14.0, r.h), 12.0, c.dim);
                ui.text(&shown, rect(r.x + 29.0, r.y, r.w - 39.0, r.h), 12.5, 600, c.text);
                let s = ui.spot(r, &name(label), 13.0, act);
                if on.is_some() {
                    s.detail = shown;
                }
                s.tip = Some(label.clone());
            });
        }
        Part::Row(_) | Part::Note { .. } | Part::Section(_) | Part::Field { .. } | Part::Prose { .. } | Part::Unknown => {}
    }
}
fn gauge(ui: &Ui, r: Rect, v: Option<f32>) {
    let (c, q) = (ui.c, r.h / 2.0);
    ui.p.fill(r, q, c.track);
    match v {
        Some(v) if v <= 0.0 => {}
        Some(v) => ui.p.fill(rect(r.x, r.y, (r.w * v).max(r.h), r.h), q, c.accent),
        None => ui.p.fill(rect(r.x + r.w * 0.35, r.y, r.w * 0.3, r.h), q, c.dim),
    }
}
fn width(sh: &Shared, st: &State, parts: &[Part], l: &Line) -> f32 {
    let mut f = Flow::bare(sh, st, 0.0);
    inline(&mut f, st, parts, l);
    f.x
}

/// The islands of all modules share one piece of glass. Those that do not fit are left out, and Core does not hear that they are visible.
pub fn islands<'a>(f: &mut Flow<'_, 'a, '_>, st: &'a State, ctx: Ctx) {
    let now = now();
    if f.down {
        return upright(f, st, ctx, now);
    }
    for (at, i) in st.ext.islands() {
        // Without the space around the islands and inside this one.
        let l = Line { module: &at.module, of: "", room: IN_ISLAND, most: ONE_ISLAND.min(ctx.w * SHARE - 12.0) - 18.0, now, big: false };
        let w = width(f.sh, st, &i.parts, &l) + 18.0;
        if f.x == 0.0 {
            f.gap(6.0);
        } else if f.x + w + 6.0 > ctx.w * SHARE {
            // One further on may be smaller.
            continue;
        }
        let r = rect(f.x, 4.0, w, f.h - 8.0);
        if let Some(ui) = &mut f.ui {
            let act = leads(st, &at.module, &i.label, &i.open, &i.action);
            let s = ui.spot(r, &i.label, 16.0, act);
            if matches!(s.act, Act::None) {
                (s.role, s.glow) = (Role::Text, None);
            }
            s.alt = Act::Open(What::Menu(Menu::Bar));
            s.detail = words(&i.parts, now);
            ui.out.items.push(at.clone());
        }
        f.gap(9.0);
        inline(f, st, &i.parts, &l);
        f.x = r.right();
    }
    if f.x > 0.0 {
        f.gap(6.0);
    }
}

/// The same on an upright bar, where each has room for a sign and a number below it.
fn upright<'a>(f: &mut Flow<'_, 'a, '_>, st: &'a State, ctx: Ctx, now: u64) {
    for (at, i) in st.ext.islands() {
        let mut m = Flow { down: true, ..Flow::bare(f.sh, st, f.h) };
        brief(&mut m, &i.label, &i.parts, now);
        let long = m.x + 12.0;
        if f.x == 0.0 {
            f.gap(6.0);
        } else if f.x + long + 6.0 > ctx.h * SHARE {
            continue;
        }
        let r = rect(4.0, f.x, f.h - 8.0, long);
        if let Some(ui) = &mut f.ui {
            // Its buttons are not there, so the first of them is the island.
            let first = || i.parts.iter().find_map(|p| if let Part::Button { label, press: does, .. } = p { Some(press(st, &at.module, label, does)) } else { None });
            let act = match leads(st, &at.module, &i.label, &i.open, &i.action) {
                Act::None => first().unwrap_or(Act::None),
                act => act,
            };
            let s = ui.spot(r, &i.label, 16.0, act);
            if matches!(s.act, Act::None) {
                (s.role, s.glow) = (Role::Text, None);
            }
            s.alt = Act::Open(What::Menu(Menu::Bar));
            s.detail = words(&i.parts, now);
            s.tip = Some([i.label.as_str(), &s.detail].join(" \u{b7} ").trim_end_matches(" \u{b7} ").into());
            ui.out.items.push(at.clone());
        }
        f.gap(6.0);
        brief(f, &i.label, &i.parts, now);
        f.x = r.bottom();
    }
    if f.x > 0.0 {
        f.gap(6.0);
    }
}
/// A sign and a number out of these parts, below each other. With neither the first letter of the name says whose it is.
fn brief(f: &mut Flow, label: &str, parts: &[Part], now: u64) {
    let (c, from) = (f.c, f.x);
    if let Some(p) = parts.iter().find(|p| matches!(p, Part::Icon { .. } | Part::Ring { .. } | Part::Progress { .. })) {
        f.add(24.0, |ui, r| match p {
            Part::Icon { mark: m, .. } => mark(ui, m, r.center(22.0, 22.0), 16.0, c.text),
            Part::Ring { level, .. } | Part::Progress { level, .. } => {
                let v = share(*level, now);
                ui.p.ring(r.cx(), r.cy(), 10.0, 2.8, v.unwrap_or(0.25), if v.is_some() { c.accent } else { c.dim }, c.track);
            }
            _ => {}
        });
    }
    // What is longer cannot be read there.
    let number = |p: &Part| match p {
        Part::Time { running, .. } => Some(time(*running, now)),
        Part::Text { text, .. } => Some(text.clone()),
        _ => None,
    };
    if let Some(n) = parts.iter().filter_map(number).find(|t| !t.is_empty() && t.chars().count() <= 6) {
        f.sized(&n, &widest(&n), 13.0, 600, c.text);
    }
    if f.x == from {
        f.add(24.0, |ui, r| letter(ui.p, &c, label, r.center(24.0, 24.0)));
    }
}
/// The pill of an upright bar while a module has something going on.
pub fn pill_brief(f: &mut Flow, st: &State) {
    let Some((at, a)) = st.ext.activity() else { return };
    f.gap(9.0);
    brief(f, &a.label, &a.parts, now());
    f.gap(9.0);
    if let Some(ui) = &mut f.ui {
        ui.out.items.push(at);
    }
}

/// The pill while a module has something going on.
pub fn pill<'a>(f: &mut Flow<'_, 'a, '_>, st: &'a State, ctx: Ctx) {
    let Some((at, a)) = st.ext.activity() else { return };
    let (before, after) = (18.0, 20.0);
    f.gap(before);
    inline(f, st, &a.parts, &Line { module: &at.module, of: "", room: IN_PILL, most: WHOLE_PILL.min(ctx.w * PILL_SHARE) - before - after, now: now(), big: false });
    f.gap(after);
    if let Some(ui) = &mut f.ui {
        ui.out.items.push(at);
    }
}
/// What the pill is called then, what it says, and what a click does.
pub fn pill_whole(st: &State) -> Option<(String, String, Act)> {
    let (at, a) = st.ext.activity()?;
    let act = match leads(st, &at.module, &a.label, &a.open, &a.action) {
        Act::None if !a.more.is_empty() => Act::Toggle(What::Grown),
        Act::None => Act::Toggle(What::Home),
        act => act,
    };
    Some((a.label.clone(), words(&a.parts, now()), act))
}

/// Parts below each other. Without an interface it only measures. Returns the height.
struct Tall<'u, 'a, 'p> {
    ui: Option<&'u mut Ui<'a, 'p>>,
    st: &'a State,
    sh: &'u Shared,
    at: &'u ItemRef,
    module: &'u str,
    /// The section these parts are in.
    list: &'u str,
    /// The space beside everything but rows, which have their own.
    pad: f32,
    /// It is something that was opened, such as a conversation, and not a list to choose from.
    reading: bool,
    /// How rows look here, because of what the others in the list have.
    rows: Rows,
    now: u64,
    x: f32,
    y: f32,
    w: f32,
}
/// What the rows of a list have in common.
#[derive(Clone, Copy, Default)]
struct Rows {
    /// Some have a time or first words, as in a list of mail.
    mail: bool,
    /// Some stand out, or it looks like a list where they may at any time: there is room for the dot, and the others step back.
    dots: bool,
    /// Each is the head of what follows.
    heads: bool,
}
impl<'a, 'p> Tall<'_, 'a, 'p> {
    fn take(&mut self, h: f32) -> Rect {
        let r = rect(self.x, self.y, self.w, h);
        self.y += h;
        r
    }
    /// For what is only to be read: a place that a screen reader finds.
    fn say(&mut self, r: Rect, text: &str) {
        if let Some(ui) = &mut self.ui {
            let s = ui.spot(r, text, 0.0, Act::None);
            (s.role, s.glow) = (Role::Text, None);
        }
    }
    fn draw(&mut self, f: impl FnOnce(&mut Ui<'a, 'p>)) {
        if let Some(ui) = &mut self.ui {
            f(ui);
        }
    }
    fn high(&self, s: &str, size: f32, weight: u16, w: f32) -> f32 {
        self.sh.measure(s, size, weight, Some(w)).1.ceil()
    }

    fn all(&mut self, parts: &[Part]) -> f32 {
        let from = self.y;
        let of = |f: fn(&Row) -> bool| parts.iter().any(|p| matches!(p, Part::Row(r) if f(r)));
        let reading = self.reading;
        self.rows = Rows { mail: of(|r| r.aside.is_some() || r.text.is_some()), dots: of(|r| r.strong) || !reading && of(|r| r.text.is_some()), heads: reading };
        let mut i = 0;
        while i < parts.len() {
            if i > 0 {
                let rows = matches!((&parts[i - 1], &parts[i]), (Part::Row(_), Part::Row(_)));
                self.y += if rows { 0.0 } else { GAP + 3.0 };
                // What was said ends here, and somebody else begins.
                if reading && matches!(parts[i], Part::Row(_)) && !matches!(parts[i - 1], Part::Row(_) | Part::Button { .. }) {
                    self.y += 14.0;
                }
            }
            let pad = if matches!(parts[i], Part::Row(_)) { 0.0 } else { self.pad };
            (self.x, self.w) = (self.x + pad, self.w - pad * 2.0);
            i += self.next(&parts[i..]);
            (self.x, self.w) = (self.x - pad, self.w + pad * 2.0);
        }
        self.y - from
    }
    /// The same for parts that hold sections, below each other.
    fn pile(&mut self, parts: &[Part]) -> f32 {
        let from = self.y;
        for (i, p) in pieces(parts).into_iter().enumerate() {
            self.y += if i > 0 { BESIDE } else { 0.0 };
            self.all(p);
        }
        self.y - from
    }
    /// Lays out something within this, in a place of its own.
    fn inner<R>(&mut self, x: f32, y: f32, w: f32, draw: bool, f: impl FnOnce(&mut Tall<'_, 'a, 'p>) -> R) -> R {
        let ui = self.ui.as_deref_mut().filter(|_| draw);
        f(&mut Tall { ui, st: self.st, sh: self.sh, at: self.at, module: self.module, list: self.list, pad: 0.0, reading: false, rows: Rows::default(), now: self.now, x, y, w })
    }

    /// Lays out what comes first, and says how many parts that were.
    fn next(&mut self, parts: &[Part]) -> usize {
        let c = self.st.pal;
        let small = |p: &Part| matches!(p, Part::Icon { .. } | Part::Dot { .. } | Part::Ring { .. } | Part::Time { .. });
        match &parts[0] {
            Part::Text { text, role } if !parts.get(1).is_some_and(|p| matches!(p, Part::Time { .. })) => {
                let (size, weight, dim) = face(*role, true);
                let h = self.high(text, size, weight, self.w);
                let r = self.take(h);
                self.say(r, text);
                self.draw(|ui| ui.p.text(text, rect(r.x, r.y, r.w, r.h + 1.0), TextStyle { size, weight, align: Align::Left, color: if dim { c.dim } else { c.text }, wrap: true }));
                1
            }
            p if small(p) || matches!(p, Part::Text { .. }) => {
                // Signs, the text they belong to, and a time after that stand in one line. The next sign begins another.
                let mut n = 1;
                let mut text = matches!(p, Part::Text { .. });
                while let Some(p) = parts.get(n) {
                    match p {
                        Part::Time { .. } => {}
                        Part::Text { .. } if !text => text = true,
                        p if !text && small(p) => {}
                        _ => break,
                    }
                    n += 1;
                }
                let r = self.take(28.0);
                self.say(r, &words(&parts[..n], self.now));
                let l = Line { module: self.module, of: "", room: self.w, most: self.w, now: self.now, big: true };
                let (st, sh) = (self.st, self.sh);
                self.draw(|ui| inline(&mut Flow::along(ui, sh, r), st, &parts[..n], &l));
                n
            }
            Part::Row(row) => {
                let same = |r: &Row| r.text.is_none() && r.aside.is_none() && !r.strong && r.check.is_none() && r.edit.is_none();
                if same(row) && !self.rows.mail && !self.rows.dots {
                    self.row(row);
                } else {
                    self.line(row);
                }
                self.month(&row.parts);
                1
            }
            Part::Section(s) => {
                let (x, y, w) = (self.x + EDGE, self.y + NAMED, self.w - EDGE * 2.0);
                let all = |t: &mut Tall<'_, 'a, 'p>| {
                    Tall {
                        ui: t.ui.as_deref_mut(),
                        list: &s.id,
                        pad: EDGE,
                        reading: s.back.is_some(),
                        st: t.st,
                        sh: t.sh,
                        at: t.at,
                        module: t.module,
                        rows: t.rows,
                        now: t.now,
                        x: t.x,
                        y: t.y,
                        w: t.w,
                    }
                    .all(&s.parts)
                };
                let h = self.inner(x, y, w, false, all).max(24.0);
                let (r, at) = (self.take(NAMED + h + EDGE), self.at);
                self.draw(|ui| named(ui, at, s, r));
                self.inner(x, y, w, true, all);
                1
            }
            Part::Field { id, label, .. } => {
                let f = part_field(self.at, false, id);
                let r = self.take(36.0);
                self.draw(|ui| ui.field(r, f, label, Some(g::ADD), 13.0));
                self.why(f);
                1
            }
            Part::Day { .. } => {
                self.chips(&parts[..1]);
                1
            }
            Part::Prose { page: Some(page), .. } if self.shows(page) => self.page(parts, page),
            Part::Prose { text, links, .. } => {
                self.prose(text, links);
                1
            }
            Part::Note { text, role } => {
                let w = self.w - 50.0;
                let h = self.high(text, 13.0, 400, w);
                let r = self.take(h + 20.0);
                self.say(r, text);
                let sign = match role {
                    Tone::Good => "check",
                    Tone::Warning => "warning",
                    Tone::Bad => "error",
                    Tone::Neutral | Tone::Active => "info",
                };
                self.draw(|ui| {
                    ui.p.fill(r, 14.0, c.card);
                    let col = if *role == Tone::Neutral { c.dim } else { tone(&c, *role) };
                    mark(ui, &Mark::Glyph(sign.into()), rect(r.x + 12.0, r.y + 10.0, 18.0, 18.0), 15.0, col);
                    ui.para(text, rect(r.x + 38.0, r.y + 10.0, w, h), 13.0, c.text);
                });
                1
            }
            Part::Button { .. } => {
                let n = parts.iter().take(3).take_while(|p| matches!(p, Part::Button { .. })).count();
                let r = self.take(36.0);
                let (st, module) = (self.st, self.module);
                self.draw(|ui| {
                    for (p, r) in parts.iter().zip(r.columns(n, 8.0)) {
                        let Part::Button { label, icon, role, press: does } = p else { continue };
                        let kind = if *role == ButtonRole::Primary { Kind::Primary } else { Kind::Normal };
                        let gl = icon.as_ref().and_then(|m| if let Mark::Glyph(n) = m { glyph(n) } else { None });
                        let act = press(st, module, label, does);
                        if *role == ButtonRole::Danger {
                            let was = std::mem::replace(&mut ui.c.text, c.bad);
                            ui.button(r, gl, label, kind, act);
                            ui.c.text = was;
                        } else {
                            ui.button(r, gl, label, kind, act);
                        }
                    }
                });
                n
            }
            Part::Switch { label, on, action } => {
                let r = self.take(44.0);
                let act = Act::Ask(Ask::with(self.module, label, action, (!on).into()));
                self.draw(|ui| {
                    ui.card(r);
                    ui.text(label, rect(r.x + 14.0, r.y, r.w - 78.0, r.h), 13.0, 400, c.text);
                    ui.toggle(r, 12.0, 16.0, *on, label, act);
                });
                1
            }
            Part::Choice { label, options, chosen, action } => {
                self.choice(label, options, chosen, action);
                1
            }
            Part::Progress { level, label } => {
                let v = share(*level, self.now);
                let r = self.take(32.0);
                self.say(r, &words(&parts[..1], self.now));
                self.draw(|ui| {
                    let mut top = rect(r.x, r.y, r.w, 20.0);
                    if let Some(v) = v {
                        ui.right(&percent(v), top.cut_right(48.0), 12.5, 400, c.dim);
                    }
                    ui.text(label, top, 13.0, 400, c.text);
                    gauge(ui, rect(r.x, r.y + 25.0, r.w, 6.0), v);
                });
                1
            }
            Part::Chart { points, top, label } => {
                let r = self.take(108.0);
                self.say(r, label);
                let h = heights(points, *top);
                self.draw(|ui| {
                    ui.card(r);
                    ui.text(label, rect(r.x + 14.0, r.y + 9.0, r.w - 28.0, 18.0), 12.5, 400, c.dim);
                    ui.p.chart(rect(r.x + 14.0, r.y + 36.0, r.w - 28.0, r.h - 50.0), &h, 2.0, c.accent, true);
                });
                1
            }
            _ => 1,
        }
    }

    /// Why the text of a field is still there, below it.
    fn why(&mut self, f: Field) {
        let Some(why) = self.st.sent.get(&f).and_then(|s| s.why.as_ref()) else { return };
        let r = self.take(20.0);
        self.say(r, why);
        self.draw(|ui| ui.text(why, rect(r.x + 4.0, r.y + 2.0, r.w - 4.0, r.h - 2.0), 11.5, 400, ui.c.bad));
    }
    /// Days and buttons in as many lines as they need, and the month that is open for one of them.
    fn chips(&mut self, parts: &[Part]) {
        let l = Line { module: self.module, of: "", room: self.w, most: self.w, now: self.now, big: true };
        let (st, sh) = (self.st, self.sh);
        let mut x = 0.0;
        for p in parts {
            let p = std::slice::from_ref(p);
            let w = width(sh, st, p, &l);
            if x > 0.0 && x + w > self.w {
                (self.y, x) = (self.y + LINE, 0.0);
            }
            let (px, py) = (self.x + x, self.y);
            self.draw(|ui| inline(&mut Flow::along(ui, sh, rect(px, py, 0.0, LINE)), st, p, &l));
            x += w + GAP;
        }
        self.y += LINE;
        self.month(parts);
    }
    /// What stands below a title that is written anew.
    fn below(&mut self, parts: &[Part]) {
        let mut i = 0;
        while i < parts.len() {
            let n = parts[i..].iter().take_while(|p| matches!(p, Part::Day { .. } | Part::Button { .. })).count();
            if n > 0 {
                self.chips(&parts[i..i + n]);
                i += n;
            } else {
                self.y += 4.0;
                i += self.next(&parts[i..]);
            }
        }
    }
    /// A month to choose from, if one of these days is open.
    fn month(&mut self, parts: &[Part]) {
        let Some(open) = self.st.picking else { return };
        let found = parts.iter().find_map(|p| match p {
            Part::Day { label, day, action } if day_key(self.module, action) == open.day => Some((label, day, action)),
            _ => None,
        });
        let Some((label, day, action)) = found else { return };
        let (st, c, module) = (self.st, self.st.pal, self.module);
        let (today, on) = (st.today(), day.as_ref().and_then(|d| Date::parse(d)));
        let least = if on.is_some() { 34.0 } else { 0.0 };
        self.y += 4.0;
        let mut r = self.take(34.0 + 20.0 + 6.0 * 30.0 + least + 14.0);
        self.y += 4.0;
        r.w = r.w.min(262.0);
        self.draw(|ui| {
            ui.p.fill(r, 14.0, c.well);
            ui.out.goal = Some(r);
            let mut a = r.inset(8.0, 6.0);
            let mut head = a.cut_top(34.0);
            let first = Date::new(open.month.y, open.month.m, 1);
            let turn = |n| Act::Pick(Some(Picking { month: first.add_months(n), ..open }));
            ui.icon_button(head.cut_right(30.0).center(28.0, 28.0), g::RIGHT, tr("Later"), turn(1));
            ui.icon_button(head.cut_right(30.0).center(28.0, 28.0), g::LEFT, tr("Earlier"), turn(-1));
            head.cut_left(6.0);
            ui.text(&month_year(first), head, 13.0, 600, c.text);
            let start = first.week_start(st.first_day());
            for (i, r) in a.cut_top(20.0).columns(7, 2.0).into_iter().enumerate() {
                ui.center(weekday_short(start.add(i as i64).weekday()).trim_end_matches('.'), r, 11.0, 400, c.faint);
            }
            let act = |d: String| Act::Ask(Ask::with(module, label, action, d.into()));
            // Always six weeks, so that nothing moves while the pages turn.
            for week in 0..6 {
                for (i, r) in a.cut_top(30.0).columns(7, 2.0).into_iter().enumerate() {
                    let d = start.add(week * 7 + i as i64);
                    let (chosen, q) = (on == Some(d), r.center(28.0, 28.0));
                    if chosen {
                        ui.p.fill(q, 10.0, c.accent);
                    } else if d == today {
                        ui.p.stroke(q, 10.0, 1.5, c.accent);
                    }
                    let col = if chosen {
                        c.on_accent
                    } else if d.m != first.m {
                        c.faint
                    } else {
                        c.text
                    };
                    ui.center(&d.d.to_string(), q, 12.5, if chosen || d == today { 600 } else { 400 }, col);
                    ui.spot(q, &long_date(d), 10.0, act(d.key())).role = Role::Radio(chosen);
                }
            }
            if on.is_some() {
                a.cut_top(4.0);
                ui.button(a.cut_top(30.0), None, tr("No day"), Kind::Quiet, act(String::new()));
            }
        });
    }
    /// Whether this is the page to show. There is one at a time, the first that is found.
    fn shows(&self, page: &Action) -> bool {
        fn first(parts: &[Part]) -> Option<&Action> {
            parts.iter().find_map(|p| match p {
                Part::Prose { page, .. } => page.as_ref(),
                Part::Section(s) => first(&s.parts),
                _ => None,
            })
        }
        let (e, at) = (&self.st.ext, self.at);
        let more = || e.activity().filter(|a| a.0 == *at).map(|a| &a.1.more);
        let parts = e.panel(at).map(|p| &p.parts).or_else(|| e.tab(at).map(|t| &t.parts)).or_else(more);
        parts.and_then(|p| first(p)).is_some_and(|p| std::ptr::eq(p, page))
    }
    /// The page in place of its text, and of the texts right after it, which are the rest of the same. Returns how many parts that were.
    fn page(&mut self, parts: &[Part], page: &Action) -> usize {
        let text = |p: &Part| if let Part::Prose { text, .. } = p { text.clone() } else { String::new() };
        let n = 1 + parts[1..].iter().take_while(|p| matches!(p, Part::Prose { page: None, .. })).count();
        let paper = self.st.paper.as_ref().filter(|p| p.key.is(self.module, page));
        // Before it: who reads a table from the left does not come to its end to learn that.
        if paper.is_some_and(|p| matches!(&p.stage, Stage::There(l) if l.side)) {
            self.next(&[Part::Note { text: tr("The right side is not shown here.").into(), role: Tone::Neutral }]);
            self.y += GAP + 3.0;
        }
        let r = rect(self.x, self.y, self.w, paper.map_or(ROOM, |p| p.high()));
        let key = Key { module: self.module.into(), page: page.clone() };
        self.draw(|ui| ui.out.page = Some(Sheet { key, r }));
        match paper.map(|p| &p.stage) {
            Some(Stage::Failed) => {
                if let Part::Prose { text, links, .. } = &parts[0] {
                    self.prose(text, links);
                }
                return 1;
            }
            Some(Stage::There(look)) => {
                self.take(r.h);
                self.say(r, &parts[..n].iter().map(text).collect::<Vec<_>>().join("\n"));
                self.draw(|ui| {
                    for l in &look.links {
                        for (i, s) in l.spots.iter().enumerate() {
                            let s = ui.spot(s.offset(r.x, r.y), &l.label, 5.0, Act::Url(l.link.clone()));
                            s.tip = Some(l.site.clone());
                            (s.rest, s.paper) = (i > 0, true);
                        }
                    }
                });
                if look.cut {
                    self.y += GAP + 3.0;
                    self.next(&[Part::Note { text: tr("The rest is not shown here.").into(), role: Tone::Neutral }]);
                }
            }
            Some(Stage::Loading(_)) | None => {
                self.next(&[Part::Progress { level: Level::Unknown, label: tr("Loading").into() }]);
                self.y = self.y.max(r.bottom());
            }
        }
        n
    }
    /// Text to read. Only the lines in sight are drawn.
    fn prose(&mut self, text: &str, links: &[ProseLink]) {
        let c = self.st.pal;
        let marked: Vec<(usize, usize)> = links.iter().map(|l| (l.from, l.to)).collect();
        let lines = self.sh.lines(text, PROSE, self.w, PROSE_LINE, &marked);
        let r = self.take(lines.height());
        self.say(r, text);
        self.draw(|ui| {
            ui.p.lines(&lines, r.x, r.y, c.text, c.accent);
            // Where each character begins, to say what a link is called.
            let starts: Vec<usize> = if links.is_empty() { vec![] } else { text.char_indices().map(|x| x.0).chain([text.len()]).collect() };
            let mut before = None;
            for (i, place) in &lines.places {
                let Some((l, site)) = links.get(*i).and_then(|l| Some((l, host(&l.link)?))) else { continue };
                let place = place.offset(r.x, r.y);
                ui.p.fill(rect(place.x, place.bottom() - 3.0, place.w, 1.0), 0.0, c.accent.alpha(c.accent.a * 0.45));
                let name = starts.get(l.from).zip(starts.get(l.to)).and_then(|(a, b)| text.get(*a..*b)).unwrap_or(site);
                let s = ui.spot(place.inset(-2.0, 0.0), name, 5.0, Act::Url(l.link.clone()));
                s.tip = Some(site.into());
                s.rest = before == Some(*i);
                before = Some(*i);
            }
        });
    }

    /// The box at the start of a row, its middle at this height.
    fn tick(&mut self, row: &Row, check: &Check, x: f32, y: f32) {
        let (c, module) = (self.st.pal, self.module);
        let act = Act::Ask(Ask::with(module, &row.title, &check.action, (!check.on).into()));
        self.draw(|ui| {
            let b = rect(x, y - 9.0, 18.0, 18.0);
            if check.on {
                ui.p.fill(b, 6.0, c.accent);
                ui.p.icon(g::CHECK, b, 11.0, c.on_accent);
            } else {
                ui.p.stroke(b, 6.0, 1.6, c.faint);
            }
            ui.spot(b.inset(-6.0, -6.0), &row.title, 9.0, act).role = Role::Toggle(check.on);
        });
    }
    /// A row with a box, a time or the like.
    fn line(&mut self, row: &Row) {
        let key = row_key(self.at, self.list, &row.id);
        let title = row.edit.as_ref().map(|e| (e, part_field(self.at, true, &e.id)));
        if let Some((e, f)) = title.filter(|t| self.st.writing(t.1)) {
            return self.anew(row, e, f);
        }
        let (st, sh, c, now, rows) = (self.st, self.sh, self.st.pal, self.now, self.rows);
        // A click on the row does the same, unless it leads somewhere; then this is a button of its own.
        let pencil = title.map(|(_, f)| (f, row.action.is_some()));
        let l = Line { module: self.module, of: &row.title, room: IN_ROW, most: f32::INFINITY, now, big: false };
        let mut end = width(sh, st, &row.parts, &l) + if pencil.is_some() { 30.0 + if row.parts.is_empty() { 0.0 } else { GAP } } else { 0.0 };
        let dot = if rows.dots { 14.0 } else { 0.0 };
        let left = EDGE + dot + if row.check.is_some() { 28.0 } else { 0.0 } + if row.icon.is_some() { 40.0 } else { 0.0 };
        // Only what can be found by pointing at the row may wait for that.
        let quiet = (row.action.is_some() || title.is_some()) && end <= self.w * 0.6 && row.parts.iter().all(|p| matches!(p, Part::Button { .. }));
        let shown = !quiet || st.over.contains(&key);
        let more = [&row.detail, &row.text].into_iter().flatten().count() as f32;
        let high = if more > 0.0 { 36.0 + more * 18.0 } else { 40.0 };
        let l = Line { most: self.w - left - EDGE, ..l };
        let mut lines: Vec<&[Part]> = vec![];
        if end > self.w * 0.6 {
            end = 0.0;
            let mut from = 0;
            for i in 1..=row.parts.len() {
                if i == row.parts.len() || width(sh, st, &row.parts[from..=i], &Line { most: f32::INFINITY, ..l }) > l.most {
                    lines.push(&row.parts[from..i]);
                    from = i;
                }
            }
        }
        let r = self.take(high + lines.len() as f32 * LINE);
        let middle = if more > 0.0 { r.y + 18.0 } else { r.y + high / 2.0 };
        // Until the module says so itself, a title on its way is the new one.
        let on_its_way = title.filter(|t| st.sent.get(&t.1).is_some_and(|s| s.ask.is_some())).map(|t| st.draft(t.1).trim()).filter(|t| !t.is_empty());
        let name = on_its_way.unwrap_or(&row.title);
        let mut a = rect(r.x + left, r.y, r.w - left - EDGE, high);
        let aside = row.aside.as_ref().filter(|_| !quiet || !shown).map(|t| (t, sh.measure(t, 11.5, 400, None).0.ceil() + 2.0));
        let room = if shown && end > 0.0 { end + 10.0 } else { 0.0 };
        let first = a.w - room - aside.map_or(0.0, |t| t.1 + 10.0);
        let weight = if row.strong || rows.heads { 600 } else { 400 };
        let wide = sh.measure(name, 13.0, weight, None).0;
        let from = self.ui.as_ref().map_or(0, |ui| ui.out.spots.len());
        let act = match (&row.action, title) {
            (Some(a), _) => Act::Ask(Ask::new(l.module, &row.title, a)),
            (None, Some((_, f))) => Act::Write(f),
            _ => Act::None,
        };
        self.draw(|ui| {
            let s = ui.spot(rect(r.x, r.y, r.w, r.h).inset(0.0, 1.0), name, 12.0, act);
            if matches!(s.act, Act::None) {
                (s.role, s.glow) = (Role::Text, None);
            }
            s.tip = (wide > first + 0.5).then(|| name.into());
            let said = [row.aside.clone(), row.detail.clone(), row.text.clone(), Some(words(&row.parts, now))];
            s.detail = said.into_iter().flatten().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
        });
        if let Some(k) = &row.check {
            self.tick(row, k, r.x + EDGE + dot, middle);
        }
        self.draw(|ui| {
            for (i, parts) in lines.iter().enumerate() {
                inline(&mut Flow::along(ui, sh, rect(a.x, r.y + high - 4.0 + i as f32 * LINE, 0.0, LINE)), st, parts, &l);
            }
            if row.strong {
                ui.p.circle(r.x + EDGE + 3.5, middle, 3.5, c.accent);
            }
            if let Some(m) = &row.icon {
                mark(ui, m, rect(a.x - 40.0, r.y, 30.0, high).center(30.0, 30.0), 16.0, c.text);
            }
            if end > 0.0 {
                let mut e = rect(a.right() - end, middle - 15.0, end, 30.0);
                // They are there all the time for the keyboard and for screen readers, only not to be seen.
                if !shown {
                    ui.p.clip(rect(r.x, r.y, 0.0, 0.0));
                }
                let first = ui.out.spots.len();
                if let Some((f, button)) = pencil {
                    let r = e.cut_right(30.0);
                    if button {
                        ui.icon_button(r, g::EDIT, &format!("{}: {}", tr("Edit"), row.title), Act::Write(f)).tip = Some(tr("Edit").into());
                    } else {
                        ui.p.icon(g::EDIT, r, 15.0, c.dim);
                    }
                }
                inline(&mut Flow::along(ui, sh, e), st, &row.parts, &l);
                if !shown {
                    ui.p.unclip();
                    ui.out.spots[first..].iter_mut().for_each(|s| s.unseen = true);
                }
            }
            ui.out.spots[from..].iter_mut().for_each(|s| s.row = key);
            let done = row.check.as_ref().is_some_and(|k| k.on);
            let back = rows.mail && rows.dots && !rows.heads && !row.strong;
            let col = if done {
                c.faint
            } else if back || on_its_way.is_some() {
                c.text.mix(c.dim, 0.6)
            } else {
                c.text
            };
            let t = rect(a.x, middle - 10.0, first, 20.0);
            ui.text(name, t, 13.0, weight, col);
            if done {
                ui.p.fill(rect(t.x, middle, wide.min(first), 1.0), 0.0, c.faint);
            }
            if let Some((t, w)) = aside {
                ui.right(t, rect(a.right() - room - w, middle - 10.0, w, 20.0), 11.5, 400, if row.strong { c.text } else { c.dim });
            }
            a.cut_top(28.0);
            if let Some(d) = &row.detail {
                ui.text(d, rect(a.x, a.cut_top(18.0).y, a.w - room, 18.0), 12.0, 400, if row.strong && rows.mail { c.text } else { c.dim });
            }
            if let Some(t) = &row.text {
                ui.text(t, a.cut_top(18.0), 12.0, 400, c.dim.alpha(c.dim.a * 0.8));
            }
        });
    }
    /// The same row while its title is written anew.
    fn anew(&mut self, row: &Row, e: &Edit, f: Field) {
        let (st, c) = (self.st, self.st.pal);
        let key = row_key(self.at, self.list, &row.id);
        let from = self.ui.as_ref().map_or(0, |ui| ui.out.spots.len());
        let dot = if self.rows.dots { 14.0 } else { 0.0 };
        let left = EDGE + dot + if row.check.is_some() { 28.0 } else { 0.0 };
        let (x, y, w) = (self.x + left, self.y, self.w - left - EDGE);
        let rest = |t: &mut Tall<'_, 'a, 'p>| {
            t.why(f);
            if !e.parts.is_empty() {
                t.y += 5.0;
                t.below(&e.parts);
            }
            t.y
        };
        let h = self.inner(x, 0.0, w, false, rest);
        let r = self.take(6.0 + 34.0 + h + 6.0);
        self.draw(|ui| {
            ui.p.fill(r.inset(0.0, 1.0), 14.0, c.card);
            if st.field == Some(f) {
                (ui.out.around, ui.out.goal) = (Some(r), Some(r));
            }
        });
        if let Some(k) = &row.check {
            self.tick(row, k, r.x + EDGE + dot, y + 23.0);
        }
        self.draw(|ui| ui.field(rect(x, y + 6.0, w, 34.0), f, &e.label, None, 13.0));
        self.inner(x, y + 40.0, w, true, rest);
        // The keyboard stays on it when the row gets another place.
        self.draw(|ui| ui.out.spots[from..].iter_mut().for_each(|s| s.row = key));
    }

    fn row(&mut self, row: &Row) {
        let c = self.st.pal;
        let high = if row.detail.is_some() { 52.0 } else { 42.0 };
        let l = Line { module: self.module, of: &row.title, room: IN_ROW, most: f32::INFINITY, now: self.now, big: false };
        let (st, sh, now) = (self.st, self.sh, self.now);
        let mut end = width(sh, st, &row.parts, &l);
        // What stands at the end may not push the title out. More than that goes below the title, on as many lines as it needs.
        let left = if row.icon.is_some() { 48.0 } else { 8.0 };
        let l = Line { most: self.w - left - 8.0, ..l };
        let mut below: Vec<&[Part]> = vec![];
        if end > self.w * 0.6 {
            end = 0.0;
            let mut from = 0;
            for i in 1..=row.parts.len() {
                if i == row.parts.len() || width(sh, st, &row.parts[from..=i], &Line { most: f32::INFINITY, ..l }) > l.most {
                    below.push(&row.parts[from..i]);
                    from = i;
                }
            }
        }
        let r = self.take(high + below.len() as f32 * LINE);
        self.draw(|ui| {
            let hit = r.inset(0.0, 1.0);
            let act = row.action.as_ref().map_or(Act::None, |a| Act::Ask(Ask::new(l.module, &row.title, a)));
            let s = ui.spot(hit, &row.title, 12.0, act);
            if matches!(s.act, Act::None) {
                (s.role, s.glow) = (Role::Text, None);
            }
            s.detail = [row.detail.clone().unwrap_or_default(), words(&row.parts, now)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
            for (i, parts) in below.iter().enumerate() {
                inline(&mut Flow::along(ui, sh, rect(r.x + left, r.y + high - 4.0 + i as f32 * LINE, 0.0, LINE)), st, parts, &l);
            }
            let mut a = rect(r.x, r.y, r.w, high).inset(8.0, 1.0);
            if let Some(m) = &row.icon {
                mark(ui, m, a.cut_left(30.0).center(30.0, 30.0), 16.0, c.text);
                a.cut_left(10.0);
            }
            if end > 0.0 {
                let e = a.cut_right(end);
                a.cut_right(10.0);
                inline(&mut Flow::along(ui, sh, e), st, &row.parts, &l);
            }
            match &row.detail {
                Some(d) => {
                    ui.text(&row.title, rect(a.x, a.y + 6.0, a.w, 20.0), 13.0, 600, c.text);
                    ui.text(d, rect(a.x, a.y + 26.0, a.w, 17.0), 12.0, 400, c.dim);
                }
                None => ui.text(&row.title, a, 13.0, 400, c.text),
            }
        });
    }

    fn choice(&mut self, label: &str, options: &[ChoiceOption], chosen: &str, action: &Action) {
        let c = self.st.pal;
        let head = self.take(24.0);
        let module = self.module;
        let act = |o: &ChoiceOption| Act::Ask(Ask::with(module, label, action, o.id.clone().into()));
        let cell = (self.w - 6.0) / options.len() as f32 - 14.0;
        let fits = options.len() <= 5 && options.iter().all(|o| self.sh.measure(&o.label, 12.5, 600, None).0 <= cell);
        let from = self.ui.as_ref().map_or(0, |ui| ui.out.spots.len());
        self.draw(|ui| ui.text(label, head, 12.5, 400, c.dim));
        if fits {
            let r = self.take(36.0);
            let items: Vec<_> = options.iter().map(|o| (o.label.clone(), o.id == chosen, act(o))).collect();
            self.draw(|ui| ui.segments(r, &items));
        } else {
            for o in options {
                let r = self.take(34.0);
                let (on, act) = (o.id == chosen, act(o));
                self.draw(|ui| {
                    ui.spot(r, &o.label, 10.0, act).role = Role::Radio(on);
                    if on {
                        ui.p.icon(g::CHECK, rect(r.x + 8.0, r.y, 16.0, r.h), 13.0, c.accent);
                    }
                    ui.text(&o.label, rect(r.x + 34.0, r.y, r.w - 42.0, r.h), 13.0, if on { 600 } else { 400 }, c.text);
                });
            }
        }
        // Which choice it is comes with every option.
        self.draw(|ui| ui.out.spots[from..].iter_mut().for_each(|s| s.detail = label.into()));
    }
}

fn height(st: &State, sh: &Shared, at: &ItemRef, parts: &[Part], w: f32) -> f32 {
    let mut t = Tall { ui: None, st, sh, at, module: &at.module, list: "", pad: 0.0, reading: false, rows: Rows::default(), now: now(), x: 0.0, y: 0.0, w };
    if sections(parts).is_empty() {
        t.all(parts)
    } else {
        t.pile(parts)
    }
}
fn draw_all(ui: &mut Ui, at: &ItemRef, parts: &[Part], r: Rect) {
    let (st, sh) = (ui.st, ui.p.shared());
    let mut t = Tall { ui: Some(ui), st, sh, at, module: &at.module, list: "", pad: 0.0, reading: false, rows: Rows::default(), now: now(), x: r.x, y: r.y, w: r.w };
    if sections(parts).is_empty() {
        t.all(parts);
    } else {
        t.pile(parts);
    }
}

fn sections(parts: &[Part]) -> Vec<&Section> {
    parts.iter().filter_map(|p| if let Part::Section(s) = p { Some(s) } else { None }).collect()
}
/// What stands outside of sections, in runs.
fn loose(parts: &[Part]) -> impl Iterator<Item = &[Part]> {
    parts.split(|p| matches!(p, Part::Section(_))).filter(|p| !p.is_empty())
}
/// In the order from the top where sections stand below each other. The one that all is for comes first, or it would open out of sight.
fn pieces(parts: &[Part]) -> Vec<&[Part]> {
    let of = |main: bool| parts.iter().filter(move |p| matches!(p, Part::Section(s) if s.main == main)).map(std::slice::from_ref);
    loose(parts).chain(of(true)).chain(of(false)).collect()
}
/// All sections as one part that scrolls. Others than before begin at the top.
fn piled(parts: &[Part], area: Rect, total: f32) -> Pane {
    Pane { id: sections(parts).iter().map(|s| s.id.as_str()).collect::<Vec<_>>().join("\n"), area, total }
}

/// The surface of a section with its name and the way back.
fn named(ui: &mut Ui, at: &ItemRef, s: &Section, r: Rect) {
    let c = ui.c;
    ui.p.fill(r, 18.0, c.card);
    let mut head = rect(r.x + EDGE, r.y + 6.0, r.w - EDGE * 2.0, NAMED - 10.0);
    if let Some(a) = &s.back {
        let b = head.cut_left(32.0).center(30.0, 30.0);
        ui.icon_button(b, g::BACK, tr("Back"), Act::Ask(Ask::new(&at.module, tr("Back"), a))).tip = Some(tr("Back").into());
        head.cut_left(4.0);
    } else {
        head.cut_left(EDGE);
    }
    head.cut_right(EDGE);
    ui.text(&s.title, head, 14.0, 600, c.text);
    let long = ui.p.measure(&s.title, 14.0, 600) > head.w + 0.5;
    let t = ui.spot(head, &s.title, 0.0, Act::None);
    (t.role, t.glow) = (Role::Text, None);
    t.tip = long.then(|| s.title.clone());
    if s.parts.is_empty() {
        ui.center(tr("Nothing here yet"), rect(r.x, r.y + NAMED, r.w, (r.h - NAMED - EDGE).min(60.0)), 12.5, 400, c.dim);
    }
}

/// How large a panel with sections is, and how wide each of them where they stand side by side.
struct Plan {
    w: f32,
    h: f32,
    beside: Option<Vec<f32>>,
}
fn plan(parts: &[Part], ctx: Ctx) -> Option<Plan> {
    let all = sections(parts);
    if all.is_empty() {
        return None;
    }
    let main = all.iter().any(|s| s.main);
    // What each would like, and what it needs at least.
    let of = |s: &&Section| match (all.len(), s.main) {
        (1, _) => (584.0, 400.0),
        (_, true) => (560.0, 400.0),
        (2, _) if main => (312.0, 260.0),
        (_, _) if main => (276.0, 250.0),
        _ => (400.0, 280.0),
    };
    let around = PAD * 2.0 + BESIDE * (all.len() - 1) as f32;
    let (best, least) = all.iter().map(of).fold((around, around), |a, b| (a.0 + b.0, a.1 + b.1));
    let (room, h) = (ctx.w - 24.0, TALL.min(ctx.h - 90.0));
    if room < least {
        return Some(Plan { w: NARROW.min(room), h, beside: None });
    }
    let w = best.min(room).floor();
    let part = (w - least) / (best - least);
    Some(Plan { w, h, beside: Some(all.iter().map(of).map(|(b, l)| l + (b - l) * part).collect()) })
}
/// A panel with sections below its title.
fn spread(ui: &mut Ui, at: &ItemRef, parts: &[Part], mut a: Rect, plan: Plan) {
    let (st, sh) = (ui.st, ui.p.shared());
    let Some(wide) = plan.beside else {
        let h = height(st, sh, at, parts, a.w);
        return ui.out.panes.push(piled(parts, a, h));
    };
    // What belongs to none of them stands above. However much that is, the sections keep most of the room.
    let h = above(parts, |p| height(st, sh, at, p, a.w));
    if h > 0.0 {
        let area = a.cut_top(h.min(a.h * 0.35));
        ui.out.panes.push(Pane { id: String::new(), area, total: h });
        a.cut_top(BESIDE);
    }
    for (s, w) in sections(parts).into_iter().zip(wide) {
        let r = a.cut_left(w);
        a.cut_left(BESIDE);
        named(ui, at, s, r);
        let area = rect(r.x + EDGE, r.y + NAMED, r.w - EDGE * 2.0, r.h - NAMED - EDGE);
        let h = Tall { ui: None, st, sh, at, module: &at.module, list: &s.id, pad: EDGE, reading: s.back.is_some(), rows: Rows::default(), now: now(), x: 0.0, y: 0.0, w: area.w }.all(&s.parts);
        ui.out.panes.push(Pane { id: s.id.clone(), area, total: h.max(1.0) });
    }
}
/// Goes through what stands above the sections, and says how high all of it is.
fn above(parts: &[Part], mut each: impl FnMut(&[Part]) -> f32) -> f32 {
    loose(parts).map(|p| each(p) + GAP + 3.0).sum::<f32>() - if loose(parts).next().is_some() { GAP + 3.0 } else { 0.0 }
}
/// One of the parts that `spread` has declared.
fn spread_body(ui: &mut Ui, at: &ItemRef, parts: &[Part], r: Rect) {
    let has = loose(parts).next().is_some() as usize;
    if ui.pane < has {
        let mut y = r.y;
        above(parts, |p| {
            let h = height(ui.st, ui.p.shared(), at, p, r.w);
            draw_all(ui, at, p, rect(r.x, y, r.w, h));
            y += h + GAP + 3.0;
            h
        });
    } else if let Some(s) = sections(parts).get(ui.pane - has) {
        let (st, sh) = (ui.st, ui.p.shared());
        Tall { ui: Some(ui), st, sh, at, module: &at.module, list: &s.id, pad: EDGE, reading: s.back.is_some(), rows: Rows::default(), now: now(), x: r.x, y: r.y, w: r.w }.all(&s.parts);
    }
}

const HEAD: f32 = 34.0;
/// Of what a row has below its title.
const LINE: f32 = 34.0;

pub fn size(st: &State, sh: &Shared, ctx: Ctx, w: &What) -> (f32, f32) {
    if let Some(p) = planned(st, w, ctx) {
        return (p.w, p.h);
    }
    let h = match w {
        What::Module(at) => st.ext.panel(at).map_or(0.0, |p| HEAD + height(st, sh, at, &p.parts, W - PAD * 2.0)),
        What::Grown => st.ext.activity().map_or(0.0, |(at, a)| HEAD + 10.0 + height(st, sh, &at, &a.more, W - PAD * 2.0)),
        _ => 0.0,
    };
    (W, (h + PAD * 2.0).ceil().min(ctx.h - 90.0))
}
fn planned(st: &State, w: &What, ctx: Ctx) -> Option<Plan> {
    match w {
        What::Module(at) => plan(&st.ext.panel(at)?.parts, ctx),
        _ => None,
    }
}
pub fn title(st: &State, w: &What) -> String {
    match w {
        What::Module(at) => st.ext.panel(at).map(|p| p.title.clone()),
        What::Grown => st.ext.activity().map(|(_, a)| a.label.clone()),
        _ => None,
    }
    .unwrap_or_default()
}
/// The panel with the pill's own line at its top, or with a title.
pub fn draw(ui: &mut Ui, w: &What) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, PAD);
    let (at, parts) = match w {
        What::Module(at) => {
            let Some(p) = st.ext.panel(at) else { return };
            ui.text(&p.title, a.cut_top(24.0), 15.0, 600, c.text);
            a.cut_top(HEAD - 24.0);
            if let Some(plan) = plan(&p.parts, ui.ctx) {
                spread(ui, at, &p.parts, a, plan);
                return ui.out.items.push(at.clone());
            }
            (at.clone(), &p.parts)
        }
        What::Grown => {
            let Some((at, p)) = st.ext.activity() else { return };
            let r = a.cut_top(HEAD);
            a.cut_top(10.0);
            let act = leads(st, &at.module, &p.label, &p.open, &p.action);
            let s = ui.spot(rect(r.x - 6.0, r.y, r.w + 12.0, r.h), &p.label, 12.0, act);
            if matches!(s.act, Act::None) {
                (s.role, s.glow) = (Role::Text, None);
            }
            s.detail = words(&p.parts, now());
            let sh = ui.p.shared();
            let l = Line { module: &at.module, of: "", room: IN_PILL, most: r.w, now: now(), big: true };
            inline(&mut Flow::along(ui, sh, r), st, &p.parts, &l);
            (at, &p.more)
        }
        _ => return,
    };
    let h = height(st, ui.p.shared(), &at, parts, a.w);
    if h > 0.0 {
        ui.out.body = Some((a, h));
    }
    ui.out.items.push(at);
}
pub fn body(ui: &mut Ui, w: &What) {
    let st = ui.st;
    let r = ui.p.area();
    match w {
        What::Module(at) => {
            if let Some(p) = st.ext.panel(at) {
                match plan(&p.parts, ui.ctx) {
                    Some(plan) if plan.beside.is_some() => spread_body(ui, at, &p.parts, r),
                    _ => draw_all(ui, at, &p.parts, r),
                }
            }
        }
        What::Grown => {
            if let Some((at, a)) = st.ext.activity() {
                draw_all(ui, &at, &a.more, r);
            }
        }
        _ => {}
    }
}

pub fn tab_height(ui: &Ui, at: &ItemRef, w: f32) -> f32 {
    ui.st.ext.tab(at).map_or(0.0, |t| height(ui.st, ui.p.shared(), at, &t.parts, w))
}
/// The list of Home on the tab of a module.
pub fn tab(ui: &mut Ui, at: &ItemRef, list: Rect) {
    let Some(t) = ui.st.ext.tab(at) else { return };
    match tab_height(ui, at, list.w) {
        h if h > 0.0 && !sections(&t.parts).is_empty() => ui.out.panes.push(piled(&t.parts, list, h)),
        h if h > 0.0 => ui.out.body = Some((list, h)),
        _ => {
            let gl = if let Mark::Glyph(n) = &t.mark { glyph(n) } else { None };
            ui.empty(list, gl.unwrap_or(g::APPS), tr("Nothing here yet"), "")
        }
    }
    ui.out.items.push(at.clone());
}
pub fn tab_body(ui: &mut Ui, at: &ItemRef) {
    if let Some(t) = ui.st.ext.tab(at) {
        let r = ui.p.area();
        draw_all(ui, at, &t.parts, r);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use smooth_compose::Gfx;
    use smooth_core::ext::{at, read, News};
    use windows::Win32::System::WinRT::*;

    fn state(items: serde_json::Value) -> State {
        let mut st = State::new(Default::default(), smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        st.ext.hear(News::On([("demo".to_string(), "Demo".to_string())].into()));
        st.ext.hear(News::Items("demo".into(), read(&items)));
        st
    }
    fn island(text: &str) -> serde_json::Value {
        json!({ "item": "island", "label": text, "parts": [{ "part": "text", "text": text }] })
    }
    /// What a view declares, without a window.
    fn out(gfx: &Gfx, st: &State, w: &What) -> Out {
        let ctx = Ctx { apps: 4, monitor: 0, w: 1000.0, h: 900.0 };
        let mut out = Out::default();
        let (w_, h) = crate::views::size(st, &gfx.shared, ctx, w);
        gfx.offscreen(w_.max(1.0) as u32, h.max(1.0) as u32, 1.0, |p| {
            let mut ui = Ui::new(p, st, ctx);
            crate::views::draw(&mut ui, w);
            out = ui.out;
        })
        .unwrap();
        out
    }

    #[test]
    fn only_what_is_drawn_counts_as_visible() {
        let _queue = unsafe {
            let _ = RoInitialize(RO_INIT_SINGLETHREADED);
            CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
        };
        let gfx = Gfx::new().unwrap();
        let long = "Quite a long name for an island";
        let st = state(json!({
            "a": island("One"), "b": island(long), "c": island(long), "d": island(long),
            "rec": { "item": "activity", "label": "Recording", "urgency": "high", "parts": [{ "part": "text", "text": "x" }], "more": [{ "part": "note", "text": "y" }] },
            "later": { "item": "activity", "label": "Later", "parts": [{ "part": "text", "text": "x" }] },
            "panel": { "item": "panel", "title": "Panel", "parts": [{ "part": "note", "text": "y" }] },
            "tab": { "item": "tab", "title": "Tab", "glyph": "camera", "parts": [] }
        }));
        // There is room for some of the islands only.
        let bar = out(&gfx, &st, &What::Island(smooth_core::config::Island::Modules));
        assert_eq!(bar.items, [at("demo", "a"), at("demo", "b")]);
        assert!(bar.spots.iter().all(|s| !s.label.is_empty() && s.role == Role::Text));
        assert_eq!(out(&gfx, &st, &What::Island(smooth_core::config::Island::Pill)).items, [at("demo", "rec")]);
        assert_eq!(out(&gfx, &st, &What::Grown).items, [at("demo", "rec")]);
        assert_eq!(out(&gfx, &st, &What::Module(at("demo", "panel"))).items, [at("demo", "panel")]);
        assert!(out(&gfx, &st, &What::Home).items.is_empty());
        let mut st = st;
        st.tab = crate::state::Tab::Module(at("demo", "tab"));
        assert_eq!(out(&gfx, &st, &What::Home).items, [at("demo", "tab")]);
    }

    fn texts(n: usize) -> Vec<serde_json::Value> {
        (0..n).map(|i| json!({ "part": "text", "text": format!("{i} is a text that is as wide as it may be in here") })).collect()
    }
    fn buttons(labels: &[&str]) -> Vec<serde_json::Value> {
        labels.iter().map(|l| json!({ "part": "button", "label": l, "action": { "command": "x" } })).collect()
    }

    #[test]
    fn text_gives_way_before_a_button_does() {
        let sh = Gfx::fonts().unwrap();
        for n in [0, 1, 3, 11] {
            let parts = [texts(n), buttons(&["Stop"])].concat();
            let st = state(json!({ "a": { "item": "activity", "label": "A", "parts": parts } }));
            let (_, a) = st.ext.activity().unwrap();
            let l = Line { module: "demo", of: "", room: IN_PILL, most: 382.0, now: 0, big: false };
            let (kept, room) = fit(&sh, &st, &a.parts, &l);
            assert!(matches!(kept.last(), Some(Part::Button { .. })), "{n}");
            assert!(width(&sh, &st, &a.parts, &l) <= l.most);
            assert_eq!(room == IN_PILL, n < 2, "as wide as before if there is room");
            assert_eq!(kept.len() == n + 1, n < 11);
        }
    }

    #[test]
    fn everything_at_the_end_of_a_row_stays_in_the_panel() {
        let _queue = unsafe {
            let _ = RoInitialize(RO_INIT_SINGLETHREADED);
            CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
        };
        let gfx = Gfx::new().unwrap();
        let four = ["Open folder", "Share", "Rename", "Delete"];
        let twelve = ["A longer label"; 12];
        for (labels, icon) in [(&four[..], None), (&four[..], Some(json!({ "glyph": "file" }))), (&four[3..], None), (&twelve[..], None)] {
            let row = |id: &str| json!({ "part": "row", "id": id, "title": "Harbour", "detail": "4:00 PM", "icon": icon, "parts": buttons(labels) });
            let st = state(json!({ "panel": { "item": "panel", "title": "Panel", "parts": [row("1"), row("2")] } }));
            let w = W - PAD * 2.0;
            let p = &st.ext.panel(&at("demo", "panel")).unwrap().parts;
            let h = height(&st, &gfx.shared, &at("demo", "panel"), p, w);
            let mut spots = vec![];
            gfx.offscreen(w as u32, h as u32, 1.0, |p| {
                let mut ui = Ui::new(p, &st, Ctx { apps: 4, monitor: 0, w: 1000.0, h: 900.0 });
                body(&mut ui, &What::Module(at("demo", "panel")));
                spots = ui.out.spots;
            })
            .unwrap();
            assert_eq!(spots.len(), 2 * (1 + labels.len()));
            for s in &spots {
                assert!(s.r.x >= 0.0 && s.r.right() <= w && s.r.bottom() <= h, "{} {:?}", s.label, s.r);
            }
            // None of them lies on another, or on the next row.
            let (first, second) = spots.split_at(1 + labels.len());
            for (i, a) in first[1..].iter().enumerate() {
                assert!(a.r.bottom() <= second[0].r.y);
                assert!(first[i + 2..].iter().all(|b| a.r.right() <= b.r.x || a.r.bottom() <= b.r.y), "{:?}", a.r);
            }
            assert_eq!(first[0].r.h > 52.0, labels.len() > 1, "one button needs no line of its own");
        }
    }

    /// What is declared around the scrolled parts and in each of them, on a screen of this size.
    fn whole(gfx: &Gfx, st: &State, w: &What, screen: (f32, f32)) -> ((f32, f32), Out, Vec<(Pane, Out)>) {
        let ctx = Ctx { apps: 4, monitor: 0, w: screen.0, h: screen.1 };
        let size = crate::views::size(st, &gfx.shared, ctx, w);
        let (mut out, mut all) = (Out::default(), vec![]);
        gfx.offscreen(size.0 as u32, size.1 as u32, 1.0, |p| {
            let mut ui = Ui::new(p, st, ctx);
            crate::views::draw(&mut ui, w);
            out = ui.out;
        })
        .unwrap();
        for (i, pane) in out.scrolled().into_iter().enumerate() {
            gfx.offscreen(pane.area.w as u32, pane.total.ceil() as u32, 1.0, |p| {
                let mut ui = Ui::new(p, st, ctx);
                ui.pane = i;
                crate::views::body(&mut ui, w);
                all.push((pane, ui.out));
            })
            .unwrap();
        }
        (size, out, all)
    }
    fn section(id: &str, main: bool, parts: serde_json::Value) -> serde_json::Value {
        json!({ "part": "section", "id": id, "title": format!("The {id}"), "main": main, "parts": parts })
    }
    fn mails(n: usize) -> serde_json::Value {
        let button = |label: &str| json!({ "part": "button", "label": label, "icon": { "glyph": "trash" }, "action": { "command": "x" } });
        (0..n)
            .map(|i| {
                json!({ "part": "row", "id": format!("{i}"), "title": "Ola from the harbour office ".repeat(1 + i % 5), "detail": "Harbour plan ".repeat(1 + i % 9), "text": "Here is the plan. ".repeat(9),
                    "aside": "4:00 PM", "strong": i % 2 == 0, "action": { "command": "read" }, "parts": [button("Archive"), button("Delete")] })
            })
            .collect()
    }
    fn panel(parts: serde_json::Value) -> (State, What) {
        (state(json!({ "p": { "item": "panel", "title": "Mail", "parts": parts } })), What::Module(at("demo", "p")))
    }

    #[test]
    fn sections_stand_side_by_side_where_there_is_room() {
        let _queue = unsafe {
            let _ = RoInitialize(RO_INIT_SINGLETHREADED);
            CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
        };
        let gfx = Gfx::new().unwrap();
        let note = json!({ "part": "note", "text": "There is no network. What is here may be old." });
        for (sections, note_too) in [(1, false), (2, false), (2, true), (3, true)] {
            let of = |n: usize| {
                let mut all: Vec<_> = (0..sections).map(|i| section(["inbox", "day", "tasks"][i], i == 0, mails(n))).collect();
                if note_too {
                    all.push(note.clone());
                }
                panel(json!(all))
            };
            let ((st, w), (few, _)) = (of(12), of(1));
            for screen in [(1920.0, 1080.0), (1366.0, 768.0), (1000.0, 600.0)] {
                let (size, out, panes) = whole(&gfx, &st, &w, screen);
                assert!(size.0 > size.1 && size.1 <= 620.0 && size.0 <= screen.0 - 16.0 && size.1 <= screen.1 - 90.0, "{size:?}");
                assert_eq!(whole(&gfx, &few, &w, screen).0, size, "its size has nothing to do with how much there is");
                assert!(out.body.is_none() && out.items == [at("demo", "p")]);
                if sections == 3 && screen.0 < 1010.0 {
                    continue;
                }
                assert_eq!(panes.len(), sections + note_too as usize);
                let lists = &panes[note_too as usize..];
                assert_eq!(lists.iter().map(|p| p.0.id.as_str()).collect::<Vec<_>>(), ["inbox", "day", "tasks"][..sections]);
                assert!(lists[1..].iter().all(|p| p.0.area.w < lists[0].0.area.w * 0.75), "the main one has the most room");
                for (i, (p, o)) in panes.iter().enumerate() {
                    assert!(p.area.x >= PAD && p.area.right() <= size.0 - PAD && p.area.bottom() <= size.1 - PAD && p.area.h > 30.0, "{p:?} {size:?}");
                    assert!(panes[i + 1..].iter().all(|(q, _)| p.area.right() <= q.area.x || p.area.bottom() <= q.area.y));
                    for s in &o.spots {
                        assert!(s.r.x >= -0.1 && s.r.right() <= p.area.w + 0.1 && s.r.y >= 0.0 && s.r.bottom() <= p.total + 0.1, "{} {:?} {p:?}", s.label, s.r);
                    }
                }
                assert!(!note_too || panes[0].0.area.w > size.0 - PAD * 2.0 - 1.0, "a note goes across all of it");
            }
            // Too narrow: below each other in one part, the main one first.
            let (size, out, panes) = whole(&gfx, &st, &w, (430.0, 900.0));
            assert!(size.0 <= 414.0 && panes.len() == 1 && out.spots.iter().all(|s| matches!(s.act, Act::None)), "{size:?}");
            let heads: Vec<_> = panes[0].1.spots.iter().filter(|s| s.label.starts_with("The ")).map(|s| s.r.y).collect();
            assert!(heads.len() == sections && heads.is_sorted());
        }
        // On a tab they are below each other as well, and another section begins at its own place.
        let tab = |id: &str| {
            let mut st = state(json!({ "tab": { "item": "tab", "title": "Mail", "glyph": "mail", "parts": [section("tasks", false, mails(3)), section(id, true, mails(3))] } }));
            st.tab = crate::state::Tab::Module(at("demo", "tab"));
            let (_, _, panes) = whole(&gfx, &st, &What::Home, (1920.0, 1080.0));
            let heads: Vec<_> = panes[0].1.spots.iter().filter(|s| s.label.starts_with("The ")).map(|s| s.label.clone()).collect();
            (panes.len(), panes[0].0.id.clone(), heads)
        };
        assert_eq!((tab("inbox").0, tab("inbox").2), (1, vec!["The inbox".to_string(), "The tasks".to_string()]));
        assert_ne!(tab("inbox").1, tab("mail:1").1);
    }

    #[test]
    fn a_panel_without_sections_is_what_it_was() {
        let _queue = unsafe {
            let _ = RoInitialize(RO_INIT_SINGLETHREADED);
            CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
        };
        let gfx = Gfx::new().unwrap();
        let row = |id: &str, detail: Option<&str>| json!({ "part": "row", "id": id, "title": "Harbour", "detail": detail, "action": { "command": "open" }, "parts": [{ "part": "button", "label": "Delete", "action": { "command": "x" } }] });
        let (st, w) = panel(json!([row("a", Some("4:00 PM")), row("b", None), { "part": "text", "text": "x" }]));
        let ((width, high), out, panes) = whole(&gfx, &st, &w, (1920.0, 1080.0));
        assert!(width == W && out.panes.is_empty() && out.body.is_some() && panes.len() == 1);
        let rows: Vec<_> = panes[0].1.spots.iter().filter(|s| s.label == "Harbour").map(|s| s.r).collect();
        assert_eq!(rows, [rect(0.0, 1.0, W - PAD * 2.0, 50.0), rect(0.0, 53.0, W - PAD * 2.0, 40.0)]);
        assert!(high < 200.0 && panes[0].1.spots.iter().all(|s| s.row == 0 && !s.rest && s.tip.is_none()));
    }

    #[test]
    fn a_mail_shows_its_buttons_where_its_time_was() {
        let _queue = unsafe {
            let _ = RoInitialize(RO_INIT_SINGLETHREADED);
            CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
        };
        let gfx = Gfx::new().unwrap();
        let (mut st, w) = panel(json!([section("inbox", true, mails(3))]));
        let look = |st: &State| whole(&gfx, st, &w, (1920.0, 1080.0)).2.remove(0).1.spots;
        let still = look(&st);
        // A row and two buttons each: always there for the keyboard and for screen readers.
        assert_eq!(still.len(), 9);
        assert!(still.iter().all(|s| s.row != 0 && !matches!(s.act, Act::None)) && still[0].row == still[2].row && still[0].row != still[3].row);
        assert!(still[0].detail.starts_with("4:00 PM, Harbour plan"));
        assert!(still[1].label.starts_with("Archive: Ola") && still[1].tip.as_deref() == Some("Archive"));
        // Until they show, what is there is the row: a finger touches what it sees.
        let on = |s: &[Spot], i: usize| crate::surface::on(s, s[i].r.cx(), s[i].r.cy());
        assert!(still.iter().enumerate().all(|(i, s)| s.unseen == (i % 3 != 0)) && on(&still, 2) == Some(0) && on(&still, 4) == Some(3));
        st.over[0] = still[3].row;
        let over = look(&st);
        assert!(on(&over, 4) == Some(4) && on(&over, 5) == Some(5) && on(&over, 2) == Some(0));
        assert!(over.iter().zip(&still).all(|(a, b)| (a.r, &a.label) == (b.r, &b.label)), "nothing moves under the pointer");
        assert!(st.over[0] == row_key(&at("demo", "p"), "inbox", "1"));
        // Nobody could find buttons that wait for the pointer on a row that is only to be read.
        let row = json!({ "part": "row", "id": "a", "title": "Ola", "aside": "4:00 PM", "check": { "on": true, "action": { "command": "tick", "input": { "id": "a" } } } });
        let (st, w) = panel(json!([row]));
        let spots = whole(&gfx, &st, &w, (1920.0, 1080.0)).2.remove(0).1.spots;
        assert!(spots[0].role == Role::Text && spots[1].role == Role::Toggle(true) && spots[1].label == "Ola");
        let Act::Ask(a) = &spots[1].act else { panic!() };
        assert_eq!((a.command.as_str(), &a.input), ("tick", &json!({ "id": "a", "value": false })));
        assert!(spots[1].r.x < 40.0, "the box is at the start");
    }

    #[test]
    fn a_title_opens_in_its_place_with_a_month_for_its_day() {
        let _queue = unsafe {
            let _ = RoInitialize(RO_INIT_SINGLETHREADED);
            CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
        };
        let gfx = Gfx::new().unwrap();
        let task = |id: &str, day: Option<&str>, action: Option<&str>| {
            json!({ "part": "row", "id": id, "title": "Call Per", "check": { "on": false, "action": { "command": "tick" } }, "action": action.map(|c| json!({ "command": c })),
                "edit": { "id": id, "label": "Title", "text": "Call Per", "action": { "command": "rename" }, "parts": [
                    { "part": "day", "label": "Due on this day of the year", "day": day, "action": { "command": "due", "input": { "id": id } } },
                    { "part": "button", "label": "Remove it from the list", "action": { "command": "remove" } }, { "part": "switch", "label": "Starred", "on": false, "action": { "command": "star" } }] } })
        };
        let (mut st, w) = panel(json!([section("inbox", true, mails(2)), section("tasks", false, json!([task("a", Some("2026-05-15"), None), task("b", None, Some("open"))]))]));
        st.now = Date::new(2026, 5, 14).at(600);
        let look = |st: &State| {
            let (p, o) = whole(&gfx, st, &w, (1920.0, 1080.0)).2.remove(1);
            assert!(o.spots.iter().all(|s| s.r.x >= 0.0 && s.r.right() <= p.area.w && s.r.bottom() <= p.total), "{p:?}");
            (o, p.total)
        };
        let f = part_field(&at("demo", "p"), true, "a");
        let (shut, low) = look(&st);
        assert!(matches!(shut.spots[0].act, Act::Write(g) if g == f) && matches!(&shut.spots[2].act, Act::Ask(a) if a.command == "open"));
        // One that leads somewhere has a pencil for it.
        assert!(shut.spots.iter().any(|s| s.label == "Edit: Call Per" && matches!(s.act, Act::Write(_))) && shut.around.is_none());
        // On the others it is only a sign: the row does the same, and the keyboard would stop twice.
        let key = row_key(&at("demo", "p"), "tasks", "a");
        st.over[0] = key;
        let over = look(&st).0;
        assert!(over.spots.len() == shut.spots.len() && over.spots.iter().filter(|s| s.row == key).count() == 2);
        assert_eq!(over.spots.iter().filter(|s| s.label.starts_with("Edit")).count(), 1);
        st.over[0] = 0;
        // What was typed is only shown while it is on its way, not when nobody has sent it.
        st.drafts.insert(f, smooth_core::edit::TextBox::new("Call Ola"));
        assert_eq!(look(&st).0.spots[0].label, "Call Per");
        st.drafts.clear();
        st.write(f);
        st.field = Some(f);
        let (o, open) = look(&st);
        let field = o.spots.iter().find(|s| s.role == Role::Field).unwrap();
        assert!(field.label == "Title" && o.caret.is_some() && open > low + 60.0);
        let around = o.around.unwrap();
        let day = o.spots.iter().find(|s| matches!(s.act, Act::Pick(Some(_)))).unwrap();
        assert_eq!(day.detail, "Tomorrow");
        assert!(around.contains(day.r.cx(), day.r.cy()) && around.contains(field.r.cx(), field.r.cy()));
        assert!(o.spots.iter().any(|s| s.label == "Starred" && around.contains(s.r.cx(), s.r.cy())));
        assert!(o.spots.iter().all(|s| (s.row == key) == around.contains(s.r.cx(), s.r.cy())), "all of it is the row");

        // The month, with the chosen day in it and a way to take it away.
        let Act::Pick(p) = day.act.clone() else { panic!() };
        st.picking = p;
        let (o, month) = look(&st);
        assert!(month > open + 200.0 && o.goal.is_some_and(|g| g.h < around.h + month - open));
        let days: Vec<_> = o.spots.iter().filter(|s| matches!(s.role, Role::Radio(_))).collect();
        assert_eq!(days.len(), 42);
        let chosen: Vec<_> = days.iter().filter(|s| s.role == Role::Radio(true)).collect();
        assert!(chosen.len() == 1 && chosen[0].label == "Friday, May 15");
        let Act::Ask(a) = &chosen[0].act else { panic!() };
        assert_eq!((a.command.as_str(), &a.input), ("due", &json!({ "id": "a", "value": "2026-05-15" })));
        let none = o.spots.iter().find(|s| s.label == "No day").unwrap();
        assert!(matches!(&none.act, Act::Ask(a) if a.input["value"] == "") && o.around.unwrap().contains(none.r.cx(), none.r.cy()));
        // The next page is as high.
        let later = o.spots.iter().find(|s| s.label == "Later").unwrap();
        let Act::Pick(p) = later.act.clone() else { panic!() };
        st.picking = p;
        assert_eq!((look(&st).1, st.picking.unwrap().month), (month, Date::new(2026, 6, 1)));
        st.picking = None;

        // It could not be saved: open, with the reason below, also when the keyboard is somewhere else.
        st.field = None;
        st.sent.insert(f, Sent { ask: None, why: Some("There is no network.".into()) });
        let (o, high) = look(&st);
        assert!(high == open + 20.0 && o.around.is_none() && o.spots.iter().any(|s| s.label == "There is no network."));
        // On its way it is a title again, the new one.
        st.sent.insert(f, Sent { ask: Some(Ask::new("demo", "Title", &Action::new("rename"))), why: None });
        st.drafts.insert(f, smooth_core::edit::TextBox::new("Call Ola"));
        let (o, high) = look(&st);
        assert!(high == low && o.spots[0].label == "Call Ola");
    }

    #[test]
    fn in_a_conversation_each_mail_has_a_head_of_its_own() {
        let _queue = unsafe {
            let _ = RoInitialize(RO_INIT_SINGLETHREADED);
            CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
        };
        let gfx = Gfx::new().unwrap();
        // The box stands where the title begins, so it says whether there is room for a dot.
        let row = |id: &str, text: Option<&str>, strong: bool| json!({ "part": "row", "id": id, "title": id, "aside": "4:00 PM", "text": text, "strong": strong, "check": { "on": false, "action": { "command": "x" } } });
        let look = |back: bool, strong: bool| {
            let (button, end) = (json!({ "part": "button", "label": "Archive", "action": { "command": "x" } }), json!({ "part": "text", "text": "No text" }));
            let mut one = section("mail:1", true, json!([button, row("a", None, strong), end, row("b", Some("Folded"), false), row("c", Some("Folded"), false)]));
            if back {
                one["back"] = json!({ "command": "inbox" });
            }
            let (st, w) = panel(json!([one]));
            let spots = whole(&gfx, &st, &w, (1920.0, 1080.0)).2.remove(0).1.spots;
            ["a", "b", "c"].map(|id| spots.iter().find(|s| s.label == id && matches!(s.role, Role::Toggle(_))).unwrap().r)
        };
        let (list, read) = (look(false, false), look(true, false));
        assert!(read.iter().zip(&list).all(|(a, b)| a.x == b.x - 14.0), "no room for dots that never come");
        assert_eq!([0, 1, 2].map(|i| read[i].y - list[i].y), [0.0, 14.0, 14.0], "only where something was said before");
        assert_eq!(look(true, true)[0].x, list[0].x, "a dot has its room");
    }

    #[test]
    fn prose_has_its_links_where_they_are_and_costs_only_what_is_in_sight() {
        let _queue = unsafe {
            let _ = RoInitialize(RO_INIT_SINGLETHREADED);
            CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
        };
        let gfx = Gfx::new().unwrap();
        // Signs that take more than one unit in UTF-16 stand before the links.
        let words = "Zażółć 🌊🌊 the plan\n\nand ";
        let long = "a link that is so long that it goes on in the next line and then in one more, because there is no end to it, and it goes on and on until it is over";
        let text = format!("{words}{long}.");
        let at_ = |s: &str| text.find(s).map(|i| text[..i].chars().count()).unwrap();
        let link = |s: &str, to: &str| json!({ "from": at_(s), "to": at_(s) + s.chars().count(), "link": to });
        let links = [link("the plan", "https://harbour.example/plan"), link(long, "https://www.tide.example/a?b=c")];
        let mut one = section("mail:1", true, json!([{ "part": "prose", "text": text, "links": links }]));
        one["back"] = json!({ "command": "inbox" });
        let (st, w) = panel(json!([one]));
        let (_, out, mut panes) = whole(&gfx, &st, &w, (1920.0, 1080.0));
        let back = out.spots.iter().find(|s| s.label == "Back").unwrap();
        assert!(matches!(&back.act, Act::Ask(a) if a.command == "inbox") && back.role == Role::Button);
        assert!(st.way_back(&w).is_some_and(|a| a.command == "inbox"), "and Escape does the same");
        let (p, o) = panes.remove(0);
        assert_eq!(o.spots[0].label, text);
        let links = &o.spots[1..];
        assert!(links.len() > 2 && links[0].label == "the plan" && links[1].label == long);
        assert!(matches!(&links[0].act, Act::Url(l) if l == "https://harbour.example/plan") && links[0].tip.as_deref() == Some("harbour.example"));
        assert!(links[1].tip.as_deref() == Some("www.tide.example") && !links[0].rest && !links[1].rest && links[2..].iter().all(|s| s.rest));
        assert!(links[0].r.y < PROSE_LINE && links[1].r.y >= PROSE_LINE * 2.0 && links.iter().all(|s| s.r.right() <= p.area.w));
        let lead = gfx.shared.measure("Zażółć 🌊🌊 ", PROSE, 400, None).0;
        assert!((links[0].r.x + 2.0 - EDGE - lead).abs() < 1.5, "{} {lead}", links[0].r.x);

        // Broken into lines once, and then only the ones in sight are drawn.
        let much: String = "Words that go on and on until the line is full. ".chars().cycle().take(MAX_PROSE).collect();
        let lines = gfx.shared.lines(&much, PROSE, 528.0, PROSE_LINE, &[]);
        assert!(lines.height() > 4000.0 && std::rc::Rc::ptr_eq(&lines, &gfx.shared.lines(&much, PROSE, 528.0, PROSE_LINE, &[])));
        assert!(!std::rc::Rc::ptr_eq(&lines, &gfx.shared.lines(&much, PROSE, 400.0, PROSE_LINE, &[])));
        assert!(lines.between(2000.0, 2480.0).len() <= 25 && lines.between(-500.0, -10.0).len() <= 1 && lines.between(1e6, 2e6).is_empty());
        let empty = gfx.shared.lines("a\n\n\nb", PROSE, 528.0, PROSE_LINE, &[]);
        assert_eq!(empty.height(), PROSE_LINE * 4.0);
    }

    /// A mail with a page: its text in two parts, and something below.
    fn paged(gfx: &Gfx, stage: Option<Stage>) -> (State, What) {
        let page = json!({ "command": "read_page", "input": { "id": "a" } });
        let row = |id: &str| json!({ "part": "row", "id": id, "title": id, "aside": "4:00 PM" });
        let parts = json!([row("a"), { "part": "prose", "text": "The first words", "page": page }, { "part": "prose", "text": "and the rest" }, row("b"), { "part": "prose", "text": "Another mail", "page": { "command": "read_page", "input": { "id": "b" } } }]);
        let mut one = section("mail:1", true, parts);
        one["back"] = json!({ "command": "inbox" });
        let (mut st, w) = panel(json!([one, section("tasks", false, json!([]))]));
        let key = Key { module: "demo".into(), page: Action::with("read_page", json!({ "id": "a" })) };
        st.paper = stage.map(|s| crate::paper::Paper::made(gfx, key, s));
        (st, w)
    }

    #[test]
    fn a_page_that_fails_leaves_the_text() {
        let _queue = unsafe {
            let _ = RoInitialize(RO_INIT_SINGLETHREADED);
            CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
        };
        let gfx = Gfx::new().unwrap();
        let look = |stage: Option<Stage>| {
            let (st, w) = paged(&gfx, stage);
            let (p, o) = whole(&gfx, &st, &w, (1920.0, 1080.0)).2.remove(0);
            let sheet = o.page.clone().unwrap();
            assert!(sheet.r.w == 528.0 && sheet.key.page.input["id"] == "a", "one page at a time, the first");
            (p.total, o.spots.iter().map(|s| s.label.clone()).collect::<Vec<_>>())
        };
        let other = ["b", "Another mail"];
        // Nobody has asked yet, or it is on its way: no text that goes away again.
        let (low, said) = look(None);
        assert_eq!(said, ["a", "Loading", other[0], other[1]]);
        assert_eq!(look(Some(Stage::Loading(0.0))), (low, said.clone()));
        assert_eq!(look(Some(Stage::Loading(900.0))), (low + 900.0 - ROOM, said), "its room is kept");
        let (_, said) = look(Some(Stage::Failed));
        assert_eq!(said, ["a", "The first words", "and the rest", other[0], other[1]]);
        // One that is cut says so, and a screen reader has all of the text.
        let page = |cut| Some(Stage::There(smooth_core::page::Look { high: 1000.0, cut, side: false, links: vec![] }));
        assert_eq!(look(page(false)), (low + 1000.0 - ROOM, ["a", "The first words\nand the rest", other[0], other[1]].map(String::from).to_vec()));
        assert_eq!(look(page(true)).1[2], "The rest is not shown here.");
        // One that is cut at the side says so before anything of it is read.
        let (high, said) = look(Some(Stage::There(smooth_core::page::Look { high: 1000.0, cut: false, side: true, links: vec![] })));
        assert!(high > low + 1000.0 - ROOM + 30.0 && said[1] == "The right side is not shown here." && said[2].starts_with("The first words"));
    }

    #[test]
    fn links_of_a_page_are_spots() {
        let _queue = unsafe {
            let _ = RoInitialize(RO_INIT_SINGLETHREADED);
            CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
        };
        let gfx = Gfx::new().unwrap();
        let link = |label: &str, spots: Vec<Rect>| smooth_core::page::Link { link: format!("https://harbour.example/{label}"), site: "harbour.example".into(), label: label.into(), spots };
        let two = vec![rect(400.0, 300.0, 120.0, 20.0), rect(0.0, 320.0, 80.0, 20.0)];
        let look = smooth_core::page::Look { high: 1000.0, cut: false, side: false, links: vec![link("plan", vec![rect(20.0, 40.0, 60.0, 18.0)]), link("two", two)] };
        let (st, w) = paged(&gfx, Some(Stage::There(look)));
        let (p, o) = whole(&gfx, &st, &w, (1920.0, 1080.0)).2.remove(0);
        let at = o.page.clone().unwrap().r;
        let links: Vec<_> = o.spots.iter().filter(|s| s.paper).collect();
        assert_eq!(links.iter().map(|s| (s.label.as_str(), s.rest)).collect::<Vec<_>>(), [("plan", false), ("two", false), ("two", true)]);
        assert_eq!(links[0].r, rect(at.x + 20.0, at.y + 40.0, 60.0, 18.0));
        for s in &links {
            assert!(matches!(&s.act, Act::Url(l) if *l == format!("https://harbour.example/{}", s.label)) && s.tip.as_deref() == Some("harbour.example") && s.role == Role::Button);
            assert!(s.r.right() <= p.area.w && s.r.bottom() <= at.bottom());
            // What is on the text is the link, not the page around it.
            let hit = crate::surface::on(&o.spots, s.r.cx(), s.r.cy()).unwrap();
            assert_eq!(o.spots[hit].label, s.label);
        }
        assert!(crate::surface::on(&o.spots, at.x + 300.0, at.y + 600.0).is_none(), "the rest of the page does nothing");
        assert!(o.spots.iter().filter(|s| !s.paper).all(|s| s.r.y < at.y + 1.0 || s.r.y > at.bottom()));
    }

    #[test]
    fn a_notice_keeps_its_buttons_to_itself_in_the_list() {
        let _queue = unsafe {
            let _ = RoInitialize(RO_INIT_SINGLETHREADED);
            CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
        };
        let gfx = Gfx::new().unwrap();
        let button = |label: &str| json!({ "label": label, "icon": { "glyph": "check" }, "action": { "command": "do" } });
        let notice = |time: u64, buttons: serde_json::Value| json!({ "item": "notice", "source": "Mail", "title": "Harbour plan", "text": "x", "time": time, "buttons": buttons, "action": { "command": "open" }, "dismiss": { "command": "hide" } });
        let long = "A label that is much longer than there is room for";
        let mut still = notice(1000, json!([]));
        still.as_object_mut().unwrap().remove("action");
        let mut st = state(json!({ "a": notice(3000, json!([button(long), button(long), button(long)])), "b": notice(2000, json!([button("Reply")])), "c": still }));
        st.gather();
        st.tab = crate::state::Tab::Notes;
        let (list, h) = out(&gfx, &st, &What::Home).body.unwrap();
        let mut spots = vec![];
        gfx.offscreen(list.w as u32, h as u32, 1.0, |p| {
            let mut ui = Ui::new(p, &st, Ctx { apps: 4, monitor: 0, w: 1000.0, h: 900.0 });
            crate::views::body(&mut ui, &What::Home);
            spots = ui.out.spots;
        })
        .unwrap();
        // Three rows, each with a cross and its own buttons. What clears them all is below the list.
        let ids: Vec<_> = spots.iter().filter_map(|s| if let Act::Notice(at, Some(a)) = &s.act { Some(format!("{}:{}", at.item, a.command)) } else { None }).collect();
        assert_eq!(ids, ["a:open", "a:do", "a:do", "a:do", "b:open", "b:do"]);
        assert_eq!(spots.iter().filter(|s| matches!(s.act, Act::NoticeDismiss(_))).count(), 3);
        let clear = |s: &[crate::ui::Spot]| s.iter().filter(|s| matches!(s.act, Act::NotesClear)).count();
        assert_eq!((clear(&spots), clear(&out(&gfx, &st, &What::Home).spots)), (0, 1));
        assert!(spots.iter().any(|s| matches!(s.act, Act::None) && s.role == Role::Text), "one that leads nowhere is only to be read");
        let rows: Vec<Rect> = spots.iter().filter(|s| s.r.w > list.w - 1.0).map(|s| s.r).collect();
        assert_eq!(rows.len(), 3);
        for s in &spots {
            assert!(rows.iter().any(|r| s.r.x >= r.x && s.r.right() <= r.right() && s.r.y >= r.y && s.r.bottom() <= r.bottom()), "{} {:?}", s.label, s.r);
        }
    }

    #[test]
    fn a_website_on_a_button_never_loses_its_end() {
        let _queue = unsafe {
            let _ = RoInitialize(RO_INIT_SINGLETHREADED);
            CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
        };
        let gfx = Gfx::new().unwrap();
        let sh = &gfx.shared;
        assert_eq!(whose(sh, "harbour.example", 500.0), "harbour.example");
        assert_eq!(whose(sh, "bank.example.com.harbour.example", 130.0), "\u{2026}.harbour.example");
        // At no width does one name look like another, and it is never cut within a part.
        for (real, other) in
            [("tidebank.example", "mytidebank.example"), ("tidebank.example", "secure-tidebank.example"), ("tide.co.uk", "sea.co.uk"), ("tidebank.example", "tidebank.example.harbour.example")]
        {
            for w in 0..260 {
                let (a, b) = (whose(sh, real, w as f32), whose(sh, other, w as f32));
                assert!(a != b || a.is_empty(), "{w}: {a}");
                let whole = |s: &str, of: &str| s.is_empty() || s == of || s.strip_prefix('\u{2026}').is_some_and(|s| of.ends_with(s) && s.starts_with('.') && s.matches('.').count() > 1);
                assert!(whole(&a, real) && whole(&b, other), "{w}: {a} {b}");
            }
        }
        assert_eq!(shorter("www.tide.co.uk"), ["\u{2026}.tide.co.uk"]);
        assert_eq!(whose(sh, "Mark as read, all of them", 40.0), "Mark as read, all of them", "the drawing cuts words at the end");
        // It is read first, and all of them stay within their room, however many websites a module names.
        let long = "bank.example.com.harbour.example";
        // On a card with two others, one that is long in itself takes more than half, or there is only the sign.
        for (label, bare) in [("tidebank.example", false), ("an-even-longer-name-of-a-harbour-bank.example", true)] {
            let button = |l: &str| json!({ "label": l, "icon": { "glyph": "link" }, "action": { "command": "x" } });
            let n: Notice =
                serde_json::from_value(json!({ "source": "Chat", "title": "Ola", "time": 1, "buttons": [button("Reply"), button("Mark as read"), button(label)], "dismiss": { "command": "x" } }))
                    .unwrap();
            let p = button_places(sh, &n, rect(0.0, 0.0, 296.0, 26.0), 296.0);
            assert_eq!((p[2].w == BARE, whose(sh, label, p[2].w - 44.0).is_empty()), (bare, bare), "{label} {p:?}");
            assert!(p[2].right() <= 296.5);
        }
        for labels in [vec!["Reply", "Mark as read", "harbour.example"], vec!["Reply to them all", "Mark as read", long], vec![long, long, "Reply"], vec![long, long, long], vec![long]] {
            let all: Vec<_> = labels.iter().map(|l| json!({ "label": l, "action": { "command": "x" } })).collect();
            let n: Notice = serde_json::from_value(json!({ "source": "Chat", "title": "Ola", "time": 1, "buttons": all, "dismiss": { "command": "x" } })).unwrap();
            let p = button_places(sh, &n, rect(0.0, 0.0, 296.0, 26.0), 296.0);
            assert!(p.iter().all(|r| r.w >= 0.0) && p.last().unwrap().right() <= 296.5, "{labels:?} {p:?}");
            if labels[2 % labels.len()] == "harbour.example" {
                assert_eq!(whose(sh, "harbour.example", p[2].w - 24.0), "harbour.example");
                assert!(p[0].w + 0.5 >= sh.measure("Reply", 12.5, 600, None).0 + 24.0, "the reply is whole, too");
            }
        }
    }

    #[test]
    fn a_line_that_leads_nowhere_opens_up_to_all_of_its_text() {
        let _queue = unsafe {
            let _ = RoInitialize(RO_INIT_SINGLETHREADED);
            CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
        };
        let gfx = Gfx::new().unwrap();
        let notice = |time: u64, text: &str, leads: serde_json::Value| json!({ "item": "notice", "source": "Chat", "title": "Ola", "text": text, "time": time, "leads": leads, "dismiss": { "command": "hide" } });
        let long = "Words that go on and on. ".repeat(20);
        let mut st = state(
            json!({ "long": notice(3000, &long, json!(null)), "short": notice(2000, "Short", json!(null)), "leads": notice(1000, &long, json!({ "to": [{ "link": "https://chat.example/" }] })) }),
        );
        st.gather();
        st.tab = crate::state::Tab::Notes;
        let look = |st: &State| {
            let (list, h) = out(&gfx, st, &What::Home).body.unwrap();
            let mut o = Out::default();
            gfx.offscreen(list.w as u32, h as u32, 1.0, |p| {
                let mut ui = Ui::new(p, st, Ctx { apps: 4, monitor: 0, w: 1000.0, h: 900.0 });
                crate::views::body(&mut ui, &What::Home);
                o = ui.out;
            })
            .unwrap();
            (o, h, list.w)
        };
        let (o, low, w) = look(&st);
        let rows: Vec<_> = o.spots.iter().filter(|s| s.r.w > w - 1.0).collect();
        assert!(matches!(&rows[0].act, Act::Unfold(_)) && matches!(rows[1].act, Act::None) && matches!(&rows[2].act, Act::Lead(..)));
        let Act::Unfold(e) = rows[0].act.clone() else { panic!() };
        st.whole = Some(e);
        let (o, high, _) = look(&st);
        let row = o.spots.iter().find(|s| matches!(s.act, Act::Unfold(_))).unwrap();
        assert!(high > low + 60.0 && row.r.h > 120.0 && o.goal == Some(row.r) && o.spots.last().unwrap().r.bottom() <= high, "{low} {high}");
        // Also where the list of notifications is switched off.
        st.cfg.home.notifications = false;
        assert!(out(&gfx, &st, &What::Home).body.is_some());
    }

    #[test]
    fn a_notice_opens_a_field_for_what_its_button_asks() {
        let _queue = unsafe {
            let _ = RoInitialize(RO_INIT_SINGLETHREADED);
            CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
        };
        let gfx = Gfx::new().unwrap();
        let lines: Vec<String> = (0..9).map(|i| format!("Line {i} has so many words in it that it needs more than one line of the list to be read")).collect();
        let notice = |time: u64, lines: &[String]| {
            json!({ "item": "notice", "source": "Messages", "title": "Ola", "text": "x", "time": time, "dismiss": { "command": "hide" },
            "buttons": [{ "label": "Reply", "action": { "command": "answer" }, "field": { "id": "ola", "label": "Reply to Ola", "lines": lines } }] })
        };
        let mut st = state(json!({ "a": notice(3000, &lines), "b": notice(2000, &[]) }));
        st.gather();
        st.tab = crate::state::Tab::Notes;
        let spots = |st: &State| {
            let (list, h) = out(&gfx, st, &What::Home).body.unwrap();
            let mut o = Out::default();
            gfx.offscreen(list.w as u32, h as u32, 1.0, |p| {
                let mut ui = Ui::new(p, st, Ctx { apps: 4, monitor: 0, w: 1000.0, h: 900.0 });
                crate::views::body(&mut ui, &What::Home);
                o = ui.out;
            })
            .unwrap();
            assert!(o.spots.last().unwrap().r.bottom() <= h);
            (o, h)
        };
        let (shut, low) = spots(&st);
        assert!(!shut.spots.iter().any(|s| s.role == Role::Field));
        for id in ["a", "b"] {
            let at = at("demo", id);
            let f = {
                let b = &st.notice(&at).unwrap().buttons[0];
                st.asks_first(&at, &Ask::new("demo", &b.label, &b.action)).unwrap()
            };
            st.field = Some(f);
            let (o, open) = spots(&st);
            let field = o.spots.iter().find(|s| s.role == Role::Field).unwrap();
            assert!(field.label == "Reply to Ola" && o.caret.is_some() && open > low + 40.0 && open < low + 140.0, "{open} {low}");
            assert!(!o.spots.iter().any(|s| matches!(s.act, Act::Submit(_))), "there is nothing to send");
            st.drafts.insert(f, smooth_core::edit::TextBox::new("On my way"));
            st.field = None;
            let row = |o: &Out| o.spots.iter().filter(|s| s.r.w > 400.0).map(|s| s.r).collect::<Vec<_>>();
            let (o, _) = spots(&st);
            let send = o.spots.iter().find(|s| matches!(s.act, Act::Submit(g) if g == f)).unwrap();
            assert!(row(&o).iter().any(|r| send.r.y >= r.y && send.r.bottom() <= r.bottom()));
            st.sent.insert(f, Sent { ask: None, why: Some("The phone is not there.".into()) });
            assert_eq!(spots(&st).1, open + 20.0);
            st.sent.insert(f, Sent { ask: Some(Ask::new("demo", "Reply", &Action::new("answer"))), why: None });
            assert!(!spots(&st).0.spots.iter().any(|s| matches!(s.act, Act::Submit(_))), "it is on its way");
            (st.sent, st.drafts) = Default::default();
        }
    }

    #[test]
    fn the_pill_shows_an_activity_by_its_urgency() {
        let a = |u: &str| state(json!({ "a": { "item": "activity", "label": "A", "urgency": u, "parts": [{ "part": "text", "text": "x" }] } }));
        let soon = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let timer = Timer { total: 60, ends: soon, paused: None, focus: false };
        for (urgency, over_a_timer) in [("high", true), ("normal", false), ("low", false)] {
            let mut st = a(urgency);
            assert_eq!(st.pill(0), Pill::Module(at("demo", "a")), "{urgency}");
            st.timer = Some(timer.clone());
            assert_eq!(st.pill(0) == Pill::Module(at("demo", "a")), over_a_timer, "{urgency}");
            st.volume_until = Some(soon);
            assert_eq!(st.pill(0), Pill::Volume);
        }
    }

    #[test]
    fn on_an_upright_bar_each_island_has_a_sign_and_a_number() {
        use smooth_core::config::{Edge, Island};
        let sh = Gfx::fonts().unwrap();
        let many = |n: usize| {
            let one = |i| {
                (
                    format!("i{i}"),
                    json!({ "item": "island", "label": "Mail", "parts": [{ "part": "icon", "glyph": "mail", "label": "Mail" }, { "part": "text", "text": "12", "role": "number" }, { "part": "text", "text": "Words that need far more room than there is" }] }),
                )
            };
            state(serde_json::Value::Object((0..n).map(one).collect()))
        };
        let ctx = Ctx { apps: 4, monitor: 0, w: 1920.0, h: 1080.0 };
        let long = |n: usize| {
            let mut st = many(n);
            st.cfg.bar.edge = Edge::Left;
            let (w, h) = super::super::bar::size(&st, &sh, ctx, Island::Modules);
            assert_eq!(w, super::super::bar::H);
            h
        };
        assert_eq!(long(0), 0.0);
        assert!(long(1) > 30.0 && long(2) > long(1) + 30.0 && long(80) <= ctx.h * SHARE + 1.0, "{} {} {}", long(1), long(2), long(80));
    }

    #[test]
    fn a_click_leads_to_a_panel_that_is_there_or_to_a_command() {
        let st = state(json!({ "panel": { "item": "panel", "title": "Panel", "parts": [] } }));
        let go = Some(Action::new("go"));
        assert!(matches!(leads(&st, "demo", "x", &Some("panel".into()), &go), Act::Toggle(What::Module(r)) if r == at("demo", "panel")));
        assert!(matches!(leads(&st, "demo", "x", &Some("gone".into()), &go), Act::Ask(a) if a.command == "go"));
        assert!(matches!(leads(&st, "demo", "x", &Some("gone".into()), &None), Act::None));
    }
}
