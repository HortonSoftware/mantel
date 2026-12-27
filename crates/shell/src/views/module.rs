//! What modules show, in the bar's own style. They only say what there is; every size and colour is chosen here.
//! `inline` lays parts out in a line, for islands, the pill and the ends of rows; `tall` below each other, for panels,
//! tabs and the grown pill.
use super::bar::{percent, Flow};
use crate::state::*;
use crate::ui::*;
use mantel_protocol::glyph::find as glyph;
use mantel_protocol::message::ItemRef;
use smooth_compose::painter::Shared;
use smooth_compose::{Align, TextStyle};
use smooth_core::color::{Color, Palette};
use smooth_core::ext::item::*;
use smooth_core::ext::{heights, share, time, words, Ask};
use smooth_core::i18n::tr;
use smooth_core::{rect, Rect};

const W: f32 = 372.0;
const PAD: f32 = 18.0;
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
        let mut f = Flow { ui: None, sh, c: st.pal, x: 0.0, y: 0.0, h: 0.0 };
        one(&mut f, st, p, l, l.room);
        f.x
    };
    let mut all: Vec<_> = parts.iter().filter(|p| !matches!(p, Part::Row(_) | Part::Note { .. } | Part::Unknown)).map(|p| (p, alone(p))).collect();
    let wide = |all: &[(&Part, f32)], room: f32| all.iter().map(|(p, w)| GAP + if matches!(p, Part::Text { .. }) { w.min(room) } else { *w }).sum::<f32>() - GAP;
    while wide(&all, LEAST) > l.most && !all.is_empty() {
        let read = all.iter().rposition(|(p, _)| !matches!(p, Part::Button { .. } | Part::Switch { .. } | Part::Choice { .. }));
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
        Part::Row(_) | Part::Note { .. } | Part::Unknown => {}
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
    let mut f = Flow { ui: None, sh, c: st.pal, x: 0.0, y: 0.0, h: 0.0 };
    inline(&mut f, st, parts, l);
    f.x
}

/// The islands of all modules share one piece of glass. Those that do not fit are left out, and Core does not hear that they are visible.
pub fn islands<'a>(f: &mut Flow<'_, 'a, '_>, st: &'a State, ctx: Ctx) {
    let now = now();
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
    module: &'u str,
    now: u64,
    x: f32,
    y: f32,
    w: f32,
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
        let mut i = 0;
        while i < parts.len() {
            if i > 0 {
                let rows = matches!((&parts[i - 1], &parts[i]), (Part::Row(_), Part::Row(_)));
                self.y += if rows { 0.0 } else { GAP + 3.0 };
            }
            i += self.next(&parts[i..]);
        }
        self.y - from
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
                self.draw(|ui| inline(&mut Flow { ui: Some(ui), sh, c, x: r.x, y: r.y, h: r.h }, st, &parts[..n], &l));
                n
            }
            Part::Row(row) => {
                self.row(row);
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
                inline(&mut Flow { ui: Some(ui), sh, c, x: r.x + left, y: r.y + high - 4.0 + i as f32 * LINE, h: LINE }, st, parts, &l);
            }
            let mut a = rect(r.x, r.y, r.w, high).inset(8.0, 1.0);
            if let Some(m) = &row.icon {
                mark(ui, m, a.cut_left(30.0).center(30.0, 30.0), 16.0, c.text);
                a.cut_left(10.0);
            }
            if end > 0.0 {
                let e = a.cut_right(end);
                a.cut_right(10.0);
                inline(&mut Flow { ui: Some(ui), sh, c, x: e.x, y: e.y, h: e.h }, st, &row.parts, &l);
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

fn height(st: &State, sh: &Shared, module: &str, parts: &[Part], w: f32) -> f32 {
    Tall { ui: None, st, sh, module, now: now(), x: 0.0, y: 0.0, w }.all(parts)
}
fn draw_all(ui: &mut Ui, module: &str, parts: &[Part], r: Rect) {
    let (st, sh) = (ui.st, ui.p.shared());
    Tall { ui: Some(ui), st, sh, module, now: now(), x: r.x, y: r.y, w: r.w }.all(parts);
}

const HEAD: f32 = 34.0;
/// Of what a row has below its title.
const LINE: f32 = 34.0;

pub fn size(st: &State, sh: &Shared, ctx: Ctx, w: &What) -> (f32, f32) {
    let h = match w {
        What::Module(at) => st.ext.panel(at).map_or(0.0, |p| HEAD + height(st, sh, &at.module, &p.parts, W - PAD * 2.0)),
        What::Grown => st.ext.activity().map_or(0.0, |(at, a)| HEAD + 10.0 + height(st, sh, &at.module, &a.more, W - PAD * 2.0)),
        _ => 0.0,
    };
    (W, (h + PAD * 2.0).ceil().min(ctx.h - 90.0))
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
            inline(&mut Flow { ui: Some(ui), sh, c, x: r.x, y: r.y, h: r.h }, st, &p.parts, &l);
            (at, &p.more)
        }
        _ => return,
    };
    let h = height(st, ui.p.shared(), &at.module, parts, a.w);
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
                draw_all(ui, &at.module, &p.parts, r);
            }
        }
        What::Grown => {
            if let Some((at, a)) = st.ext.activity() {
                draw_all(ui, &at.module, &a.more, r);
            }
        }
        _ => {}
    }
}

/// The list of Home on the tab of a module.
pub fn tab(ui: &mut Ui, at: &ItemRef, list: Rect) {
    let Some(t) = ui.st.ext.tab(at) else { return };
    match height(ui.st, ui.p.shared(), &at.module, &t.parts, list.w) {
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
        draw_all(ui, &at.module, &t.parts, r);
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
            let h = height(&st, &gfx.shared, "demo", p, w);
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
        // Three rows, each with a cross and its own buttons, and one to clear them all.
        let ids: Vec<_> = spots.iter().filter_map(|s| if let Act::Notice(at, Some(a)) = &s.act { Some(format!("{}:{}", at.item, a.command)) } else { None }).collect();
        assert_eq!(ids, ["a:open", "a:do", "a:do", "a:do", "b:open", "b:do"]);
        assert_eq!(spots.iter().filter(|s| matches!(s.act, Act::NoticeDismiss(_))).count(), 3);
        assert!(matches!(spots.last().unwrap().act, Act::NotesClear) && spots.last().unwrap().r.bottom() <= h);
        assert!(spots.iter().any(|s| matches!(s.act, Act::None) && s.role == Role::Text), "one that leads nowhere is only to be read");
        let rows: Vec<Rect> = spots.iter().filter(|s| s.r.w > list.w - 1.0).map(|s| s.r).collect();
        assert_eq!(rows.len(), 3);
        for s in &spots {
            assert!(matches!(s.act, Act::NotesClear) || rows.iter().any(|r| s.r.x >= r.x && s.r.right() <= r.right() && s.r.y >= r.y && s.r.bottom() <= r.bottom()), "{} {:?}", s.label, s.r);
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
            assert_eq!(st.pill(), Pill::Module(at("demo", "a")), "{urgency}");
            st.timer = Some(timer.clone());
            assert_eq!(st.pill() == Pill::Module(at("demo", "a")), over_a_timer, "{urgency}");
            st.volume_until = Some(soon);
            assert_eq!(st.pill(), Pill::Volume);
        }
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
