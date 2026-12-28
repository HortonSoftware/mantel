//! The pill's main panel: music, timer, things kept, the day.
use super::bar::{greeting, music_color};
use crate::state::*;
use crate::ui::*;
use mantel_protocol::glyph::find;
use mantel_protocol::item::{Mark, NoticeButton};
use smooth_compose::painter::Shared;
use smooth_compose::Align;
use smooth_core::date::{countdown, minutes};
use smooth_core::ext::Ask;
use smooth_core::i18n::{capital, long_date, tr, weekday_short};
use smooth_core::notices::Entry;
use smooth_core::stash::StashKind;
use smooth_core::{rect, Rect};

const W: f32 = 456.0;
const PAD: f32 = 18.0;
const LIST: f32 = 186.0;
/// The least of a list that is still of use.
const LEAST: f32 = 96.0;
/// With the calendar beside the rest, and the gap between the two.
const WIDE: f32 = 2.0 * W - 2.0 * PAD + GAP;
const GAP: f32 = 24.0;
/// The parts of the panel, each with the gap below it.
const HEAD: f32 = PAD + 50.0 + 12.0;
const MEDIA: f32 = 116.0 + 10.0;
const TIMER: f32 = 52.0 + 10.0;
const TABS: f32 = 36.0 + 10.0 + 10.0;
const WEEK: f32 = 40.0;
/// One event, and so many of a day at once.
const LINE: f32 = 40.0;
const LINES: usize = 4;
/// The most dots below a day.
const DOTS: usize = 3;
/// Below the field, if something did not work.
const WHY: f32 = 20.0;

fn tabs(st: &State) -> Vec<Tab> {
    let h = &st.cfg.home;
    let ours = [(h.stash, Tab::Stash), (h.todo, Tab::Todo), (h.notifications || matches!(st.field, Some(Field::Typed(_))) || st.whole.is_some(), Tab::Notes)];
    ours.into_iter().filter(|t| t.0).map(|t| t.1).chain(st.ext.tabs().map(|t| Tab::Module(t.0))).collect()
}
/// The tab on show; the chosen one may have been switched off.
fn tab(st: &State) -> Option<Tab> {
    let t = tabs(st);
    t.iter().find(|x| **x == st.tab).or(t.first()).cloned()
}
/// The shape of the panel: with the calendar below everything else, or beside it where the screen is too low for that.
/// It goes by what may be in the panel, so that nothing moves to another place when music begins.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    wide: bool,
    month: bool,
    /// The height of what is in a tab, and the lines of a day.
    list: f32,
    lines: usize,
}
fn shape(st: &State, ctx: Ctx) -> Shape {
    let h = &st.cfg.home;
    let room = ctx.h - 24.0;
    let tabs = tab(st).is_some();
    let above = if h.media { MEDIA } else { 0.0 } + if h.timer { TIMER } else { 0.0 } + if tabs { TABS } else { 0.0 };
    let list = if tabs { LIST } else { 0.0 };
    let below = |month, lines| if h.calendar { calendar_height(if month { 6 } else { 1 }, lines) } else { 0.0 };
    let as_ever = Shape { wide: false, month: h.month, list: LIST, lines: LINES };
    if !h.calendar || HEAD + above + list + below(h.month, LINES) <= room {
        return as_ever;
    }
    let lines = |left: f32| ((left / LINE) as usize).clamp(1, LINES);
    if above > 0.0 && WIDE <= ctx.w - 24.0 {
        let month = h.month && HEAD + below(true, 1) <= room;
        return Shape { wide: true, month, lines: lines(room - HEAD - below(month, 0)), ..as_ever };
    }
    let least = list.min(LEAST);
    let month = h.month && HEAD + above + least + below(true, 1) <= room;
    let left = room - HEAD - above - below(month, 0);
    let lines = lines(left - list);
    Shape { month, lines, list: (left - lines as f32 * LINE).clamp(LEAST, LIST), ..as_ever }
}
fn calendar_height(weeks: i64, lines: usize) -> f32 {
    34.0 + 22.0 + weeks as f32 * WEEK + 8.0 + lines as f32 * LINE + 8.0 + 40.0 + PAD - 4.0
}
/// Room for so many lines of the day. Beside the rest the calendar stays as high as it is.
fn lines(st: &State, s: &Shape) -> usize {
    if s.wide {
        s.lines
    } else {
        st.agenda(st.day).len().clamp(1, s.lines)
    }
}

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let h = &st.cfg.home;
    let s = shape(st, ctx);
    let mut y = 0.0;
    if h.media && st.track.is_some() {
        y += MEDIA;
    }
    if h.timer {
        y += TIMER;
    }
    if tab(st).is_some() {
        y += TABS + s.list;
    }
    let mut below = 0.0;
    if h.calendar {
        below = calendar_height(if s.month { st.weeks().1 } else { 1 }, lines(st, &s));
        if st.not_added().is_some() {
            below += WHY;
        }
    }
    let (w, y) = if s.wide { (WIDE, below.max(y + PAD - 10.0)) } else { (W, y + below) };
    (w, (HEAD + y).min(ctx.h - 24.0))
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let h = &st.cfg.home;
    let mut a = ui.p.area().inset(PAD, PAD);
    let mut head = a.cut_top(50.0);
    a.cut_top(12.0);
    let set = head.cut_right(36.0);
    ui.icon_button(set.center(34.0, 34.0), g::SETTINGS, tr("Settings"), Act::Open(What::Settings(Page::General)));
    let time = st.clock(minutes(st.now));
    let w = ui.p.measure(&time, 30.0, 600) + 6.0;
    ui.right(&time, head.cut_right(w), 30.0, 600, c.text);
    head.cut_right(10.0);
    ui.text(&greeting(st), rect(head.x, head.y + 2.0, head.w, 26.0), 19.0, 600, c.text);
    ui.text(&capital(&long_date(st.today())), rect(head.x, head.y + 28.0, head.w, 18.0), 12.5, 400, c.dim);

    let shape = shape(st, ui.ctx);
    let mut beside = a;
    if shape.wide {
        a = beside.cut_left(W - 2.0 * PAD);
        beside.cut_left(GAP);
    }
    if h.media && st.track.is_some() {
        media(ui, a.cut_top(116.0));
        a.cut_top(10.0);
    }
    if h.timer {
        timer(ui, a.cut_top(52.0));
        a.cut_top(10.0);
    }
    if let Some(on) = tab(st) {
        let items: Vec<_> = tabs(st)
            .into_iter()
            .map(|t| {
                let (name, n) = match &t {
                    Tab::Module(at) => (st.ext.tab(at).map_or("", |t| &t.title), 0),
                    Tab::Stash => (tr("Stash"), 0),
                    Tab::Todo => (tr("To do"), st.todos.iter().filter(|t| !t.done).count()),
                    Tab::Notes => (tr("Notifications"), st.unread()),
                };
                (if n > 0 { format!("{name}  {n}") } else { name.to_string() }, t == on, Act::Tab(t))
            })
            .collect();
        ui.segments(a.cut_top(36.0), &items);
        a.cut_top(10.0);
        let mut list = a.cut_top(if shape.wide { a.h } else { shape.list });
        a.cut_top(10.0);
        if on == Tab::Todo {
            ui.field(list.cut_bottom(36.0), Field::Todo, tr("Add a to-do"), Some(g::ADD), 13.0);
            list.cut_bottom(6.0);
        }
        let rows = rows(st, &on);
        if let Tab::Module(at) = &on {
            super::module::tab(ui, at, list);
        } else if rows == 0 {
            match on {
                Tab::Module(_) => {}
                Tab::Stash => ui.empty(list, g::STASH, tr("Nothing here yet"), tr("What you copy waits here for you")),
                Tab::Todo => ui.empty(list, g::TODO, tr("All done"), tr("Write down what you must not forget")),
                Tab::Notes if st.notes_denied => {
                    ui.empty(rect(list.x, list.y, list.w, list.h - 40.0), g::BELL, tr("Windows is not sharing notifications"), tr("Allow access in Windows settings"));
                    let b = rect(list.cx() - 80.0, list.bottom() - 44.0, 160.0, 32.0);
                    ui.button(b, None, tr("Open settings"), Kind::Normal, Act::Url("ms-settings:privacy-notifications".into()));
                }
                Tab::Notes => ui.empty(list, g::BELL, tr("No notifications"), tr("Enjoy the quiet")),
            }
        } else {
            let extra = if on == Tab::Todo { 0.0 } else { 34.0 };
            ui.out.body = Some((list, tall(st, ui.p.shared(), &on, list.w) + extra));
        }
    }
    if h.calendar {
        calendar(ui, if shape.wide { beside } else { a }, &shape);
    }
}

fn player_target(st: &State, source: &str) -> Option<Act> {
    if source.is_empty() {
        return None;
    }
    let windows = st.wins.iter().filter_map(|w| Some((st.owner.get(&w.hwnd)?.as_str(), w.aumid.as_str(), w.exe.as_str())));
    if let Some(id) = smooth_core::tasks::media_owner(source, windows) {
        return Some(Act::App(id.to_owned()));
    }
    let apps: Vec<(&str, &str)> = st.apps.iter().map(|a| (a.id.as_str(), a.target.as_str())).collect();
    let idx = smooth_core::tasks::match_app(source, source, &apps)?;
    Some(Act::Launch(st.apps[idx].id.clone()))
}

fn media(ui: &mut Ui, r: Rect) {
    let (st, c) = (ui.st, ui.c);
    let Some(t) = &st.track else { return };
    let tint = music_color(st);
    let open = player_target(st, &t.app);
    ui.p.fill_gradient(r, 18.0, &[(0.0, tint.alpha(0.26)), (1.0, tint.alpha(0.07))], true);
    let mut a = r.inset(12.0, 12.0);
    let cover = a.cut_left(92.0);
    match &st.cover {
        Some(k) => ui.p.image(&k.1, cover, 13.0, 1.0),
        None => {
            ui.p.fill(cover, 13.0, c.track);
            ui.picture(&IconRef::App(t.app.clone()), cover.center(44.0, 44.0));
        }
    }
    if let Some(act) = &open {
        let s = ui.spot(cover, tr("Open"), 13.0, act.clone());
        s.detail = t.title.clone();
    }
    a.cut_left(14.0);
    let mut top = a.cut_top(40.0);
    if t.sources > 1 {
        let b = top.cut_right(30.0);
        ui.icon_button(rect(b.x, b.y, 28.0, 28.0), g::CAST, tr("Another player"), Act::Media(smooth_platform::media::Cmd::Other));
    }
    // The mini player has a line in the menu while a video can be taken, or put back. Here it is at hand.
    // While it still has to be set up, that is offered here, where somebody would want it.
    let browser = ["chrome", "msedge"].into_iter().find(|b| t.app.to_lowercase().contains(b));
    if let Some((at, line)) = st.ext.lines().find(|(at, l)| at.module == "miniplayer" && (at.item == "video" || l.setup && browser.is_some())) {
        let b = top.cut_right(30.0);
        let glyph = if let Some(Mark::Glyph(name)) = &line.icon { find(name) } else { None };
        let mut ask = Ask::new(&at.module, &line.title, &line.action);
        if line.setup {
            // In the one that plays, whichever Windows would take.
            ask.input = mantel_protocol::json!({ "browser": browser });
        }
        ui.icon_button(rect(b.x, b.y, 28.0, 28.0), glyph.unwrap_or(g::CAST), &line.title, Act::Ask(ask));
    }
    let artist = if t.artist.is_empty() { tr("Unknown artist") } else { &t.artist };
    ui.text(&t.title, rect(top.x, top.y, top.w, 21.0), 14.5, 600, c.text);
    ui.text(artist, rect(top.x, top.y + 20.0, top.w, 18.0), 12.5, 400, c.dim);
    if let Some(act) = open {
        let tw = ui.p.measure(&t.title, 14.5, 600).max(ui.p.measure(artist, 12.5, 400));
        let hit = rect(top.x - 4.0, top.y, (tw + 8.0).min(top.w + 4.0), top.h);
        let s = ui.spot(hit, tr("Open"), 8.0, act);
        s.detail = t.title.clone();
    }
    let mut keys = a.cut_bottom(32.0);
    let now = t.now();
    if t.duration > 0.0 {
        let line = rect(a.x, a.y + 3.0, a.w, 14.0);
        let bar = rect(line.x, line.cy() - 2.0, line.w, 4.0);
        let v = (now / t.duration) as f32;
        ui.p.fill(bar, 2.0, c.track);
        ui.p.fill(rect(bar.x, bar.y, (bar.w * v).max(4.0), 4.0), 2.0, tint);
        if t.can_seek {
            ui.p.circle(bar.x + bar.w * v, bar.cy(), 5.0, tint.mix(c.text, 0.3));
            let s = ui.spot(line, tr("Position"), 0.0, Act::Slide(Slide::Seek));
            s.role = Role::Slider;
            s.glow = None;
            s.value = v;
        }
        let w = 56.0;
        ui.text(&countdown(now as i64), keys.cut_left(w), 11.5, 400, c.dim);
        ui.right(&countdown(t.duration as i64), keys.cut_right(w), 11.5, 400, c.dim);
    }
    use smooth_platform::media::Cmd;
    transport_keys(ui, keys, t.playing, t.can_prev.then_some(Cmd::Prev), Some(Cmd::Toggle), t.can_next.then_some(Cmd::Next));
}

pub(super) fn transport_keys(
    ui: &mut Ui,
    keys: Rect,
    playing: bool,
    prev: Option<smooth_platform::media::Cmd>,
    toggle: Option<smooth_platform::media::Cmd>,
    next: Option<smooth_platform::media::Cmd>,
) {
    let c = ui.c;
    let m = keys.center(128.0, 32.0);
    let [p, k, n] = [0.0, 48.0, 96.0].map(|x| rect(m.x + x, m.y, 32.0, 32.0));
    if let Some(cmd) = prev {
        ui.icon_button(p, g::PREV, tr("Previous"), Act::Media(cmd));
    }
    if let Some(cmd) = toggle {
        ui.p.circle(k.cx(), k.cy(), 16.0, c.text);
        let ink = if c.dark { smooth_core::color::rgb(0x111114) } else { smooth_core::color::Color::WHITE };
        ui.p.icon(if playing { g::PAUSE } else { g::PLAY }, k, 14.0, ink);
        ui.spot(k, if playing { tr("Pause") } else { tr("Play") }, 16.0, Act::Media(cmd));
    }
    if let Some(cmd) = next {
        ui.icon_button(n, g::NEXT, tr("Next"), Act::Media(cmd));
    }
}

fn timer(ui: &mut Ui, r: Rect) {
    let (st, c) = (ui.st, ui.c);
    ui.card(r);
    let mut a = r.inset(10.0, 9.0);
    if let Some(t) = &st.timer {
        let left = t.left().as_secs_f32();
        let ring = a.cut_left(34.0);
        ui.p.ring(ring.cx(), ring.cy(), 13.0, 3.2, left / t.total.max(1) as f32, c.accent, c.track);
        a.cut_left(10.0);
        ui.text(&countdown(left.ceil() as i64), a.cut_left(86.0), 20.0, 600, c.text);
        ui.icon_button(a.cut_right(34.0), g::CLOSE, tr("End"), Act::TimerStop);
        a.cut_right(4.0);
        let (gl, l) = if t.paused.is_some() { (g::PLAY, tr("Resume")) } else { (g::PAUSE, tr("Pause")) };
        ui.icon_button(a.cut_right(34.0), gl, l, Act::TimerPause);
        ui.text(if t.focus { tr("Focus: alerts are quiet") } else { tr("Timer") }, a, 12.5, 400, c.dim);
        return;
    }
    let focus = a.cut_right(118.0);
    let m = st.cfg.home.focus_minutes;
    ui.button(focus, Some(g::FOCUS), &format!("{} {m}", tr("Focus")), Kind::Primary, Act::Focus);
    a.cut_right(8.0);
    for n in [15, 5] {
        ui.button(a.cut_right(if n > 9 { 62.0 } else { 55.0 }), None, &format!("{n} {}", tr("min")), Kind::Normal, Act::Timer(n * 60)).label = format!("{} {n} {}", tr("Timer"), tr("min"));
        a.cut_right(6.0);
    }
    ui.spot(a, tr("Set a timer"), 10.0, Act::Field(Field::Timer)).role = Role::Field;
    ui.p.icon(g::TIMER, a.cut_left(20.0), 15.0, c.dim);
    a.cut_left(6.0);
    ui.edit(a, Field::Timer, tr("Timer: 1h 30…"), 13.0);
}

fn rows(st: &State, t: &Tab) -> usize {
    match t {
        Tab::Module(_) => 0,
        Tab::Stash => st.stash.items.len(),
        Tab::Todo => st.todos.len(),
        Tab::Notes => st.history.len(),
    }
}
/// A notification, and one with buttons below it.
const NOTE: f32 = 62.0;
/// The words of a notification: two lines, or what was said before while an answer is being written.
const WORDS: f32 = 32.0;
const SAID: f32 = 66.0;
/// Beside the words are the icon and the cross.
const BESIDE: f32 = 82.0;
fn entry_height(st: &State, sh: &Shared, e: &Entry, w: f32) -> f32 {
    let shut = || NOTE - WORDS + whole(st, sh, e, w - BESIDE).map_or(WORDS, |s| s.1);
    let Entry::Module { at, .. } = e else { return shut() };
    let Some(n) = st.notice(at).filter(|n| !n.buttons.is_empty()) else { return shut() };
    let Some((f, b)) = st.answering(at, n) else { return shut() + 36.0 };
    let words = said(sh, b, w - BESIDE).map_or(WORDS, |s| s.1);
    let why = st.sent.get(&f).is_some_and(|s| s.why.is_some());
    NOTE - WORDS + words + 36.0 + 42.0 + if why { 20.0 } else { 0.0 }
}
/// The words of a line as they are, and how high they are. `None`: it has none.
fn all(st: &State, sh: &Shared, e: &Entry, w: f32) -> Option<(String, f32)> {
    let text = match e {
        Entry::Windows(id) => st.notes.iter().find(|n| n.id == *id)?.body.trim(),
        Entry::Module { at, .. } => st.notice(at)?.text.as_deref()?.trim(),
    };
    let h = sh.measure(text, 12.0, 400, Some(w)).1.ceil() + 2.0;
    (!text.is_empty()).then(|| (text.to_string(), h.max(WORDS)))
}
/// The same for the one that somebody has opened up.
fn whole(st: &State, sh: &Shared, e: &Entry, w: f32) -> Option<(String, f32)> {
    st.is_whole(e).then(|| all(st, sh, e, w))?
}
/// What was said before, as much of the end of it as there is room for, and how high that is.
fn said(sh: &Shared, b: &NoticeButton, w: f32) -> Option<(String, f32)> {
    let lines = &b.field.as_ref()?.lines;
    let of = |from: usize| {
        let t = lines[from..].join("\n");
        let h = sh.measure(&t, 12.0, 400, Some(w)).1.ceil() + 2.0;
        (t, h)
    };
    let last = lines.len().checked_sub(1)?;
    let (t, h) = (0..=last).map(of).find(|(_, h)| *h <= SAID).unwrap_or_else(|| of(last));
    Some((t, h.clamp(WORDS, SAID)))
}
/// All rows of a tab.
fn tall(st: &State, sh: &Shared, t: &Tab, w: f32) -> f32 {
    match t {
        Tab::Notes => st.history.iter().map(|e| entry_height(st, sh, e, w)).sum(),
        t => rows(st, t) as f32 * row_height(t),
    }
}
fn row_height(t: &Tab) -> f32 {
    match t {
        Tab::Module(_) => 0.0,
        Tab::Stash => 46.0,
        Tab::Todo => 36.0,
        Tab::Notes => NOTE,
    }
}
pub fn ago(st: &State, utc: i64) -> String {
    let s = (super::bar::utc(st) - utc).max(0);
    match s {
        0..=59 => tr("now").into(),
        60..=3599 => format!("{} {}", s / 60, tr("min")),
        3600..=86399 => format!("{} {}", s / 3600, tr("h")),
        _ => smooth_core::i18n::plural((s / 86400) as u64, "day", "days"),
    }
}

pub fn body(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let Some(t) = tab(st) else { return };
    let mut a = ui.p.area();
    let h = row_height(&t);
    match t {
        Tab::Module(at) => super::module::tab_body(ui, &at),
        Tab::Stash => {
            for i in &st.stash.items {
                let mut r = a.cut_top(h);
                let hit = rect(r.x, r.y + 1.0, r.w, h - 2.0);
                let title = super::clips::title(i);
                let sub = if matches!(i.kind, StashKind::Code { .. }) { super::clips::about(i) } else { String::new() };
                let s = ui.spot(hit, &format!("{}: {title}", tr("Copy")), 12.0, Act::StashCopy(i.id));
                s.alt = Act::Open(What::Menu(Menu::Stash(i.id)));
                s.take = Some(i.id);
                r.cut_left(6.0);
                super::clips::tile(ui, i, r.cut_left(34.0).center(34.0, 34.0), 9.0);
                r.cut_left(10.0);
                ui.icon_button(r.cut_right(30.0).center(28.0, 28.0), g::CLOSE, tr("Delete"), Act::StashDelete(i.id));
                if i.pinned {
                    ui.p.icon(g::PIN, r.cut_right(20.0), 12.0, c.accent);
                }
                ui.right(&ago(st, i.at), r.cut_right(58.0), 11.5, 400, c.faint);
                r.cut_right(8.0);
                if sub.is_empty() {
                    ui.text(&title, r, 13.0, 400, c.text);
                } else {
                    ui.text(&title, rect(r.x, r.y + 5.0, r.w, 20.0), 14.0, 600, c.text);
                    ui.text(&sub, rect(r.x, r.y + 24.0, r.w, 16.0), 11.5, 400, c.dim);
                }
            }
            let [more, clear] = a.center(a.w.min(340.0), 28.0).columns(2, 8.0)[..] else { return };
            ui.button(more, None, tr("Show everything"), Kind::Quiet, Act::Open(What::Clips));
            ui.button(clear, None, tr("Clear everything"), Kind::Quiet, Act::StashClear);
        }
        Tab::Todo => {
            for (i, t) in st.todos.iter().enumerate() {
                let mut r = a.cut_top(h);
                let hit = rect(r.x, r.y + 1.0, r.w, h - 2.0);
                let s = ui.spot(hit, &t.text, 10.0, Act::TodoDone(i));
                s.role = Role::Toggle(t.done);
                r.cut_left(8.0);
                let b = r.cut_left(20.0).center(18.0, 18.0);
                if t.done {
                    ui.p.fill(b, 6.0, c.accent);
                    ui.p.icon(g::CHECK, b, 11.0, c.on_accent);
                } else {
                    ui.p.stroke(b, 6.0, 1.6, c.faint);
                }
                r.cut_left(10.0);
                ui.icon_button(r.cut_right(30.0).center(26.0, 26.0), g::CLOSE, tr("Delete"), Act::TodoDelete(i));
                ui.text(&t.text, r, 13.0, 400, if t.done { c.faint } else { c.text });
            }
        }
        Tab::Notes => {
            for e in &st.history {
                let sh = ui.p.shared();
                let mut r = a.cut_top(entry_height(st, sh, e, a.w));
                let hit = rect(r.x, r.y + 1.0, r.w, r.h - 2.0);
                let mut below = r.y + NOTE + 1.0;
                r.h = NOTE;
                // One or the other: a notification of Windows, or a notice of a module.
                let (mut note, mut notice) = (None, None);
                let leads;
                let (app, title, body, when, act, away) = match e {
                    Entry::Windows(id) => {
                        let Some(n) = st.notes.iter().find(|n| n.id == *id) else { continue };
                        note = Some(n);
                        leads = st.note_leads(n);
                        (&n.app, &n.title, n.body.as_str(), ago(st, n.at), Act::NoteOpen(n.id), Act::NoteDismiss(n.id))
                    }
                    Entry::Module { at, .. } => {
                        let Some(n) = st.notice(at) else { continue };
                        notice = Some((at, n));
                        leads = st.leads(at, n);
                        let text = n.text.as_deref().unwrap_or("");
                        (&n.source, &n.title, text, ago(st, (n.time / 1000) as i64), st.click(at, n), Act::NoticeDismiss(at.clone()))
                    }
                };
                // One that leads nowhere opens up, if it has more to say than what is seen.
                let act = match leads {
                    true => act,
                    false if st.is_whole(e) || all(st, sh, e, r.w - BESIDE).is_some_and(|a| a.1 > WORDS + 1.0) => Act::Unfold(e.clone()),
                    false => Act::None,
                };
                if st.is_whole(e) {
                    ui.out.goal = Some(hit);
                }
                let detail = match (&act, notice) {
                    (Act::Unfold(_), _) if !st.is_whole(e) => tr("more").into(),
                    (Act::Unfold(_) | Act::None, _) => String::new(),
                    (_, Some((at, n))) => st.opens(at, n),
                    (_, None) => tr("Open").into(),
                };
                let still = matches!(act, Act::None);
                let s = ui.spot(hit, &format!("{app}: {title}. {body}"), 12.0, act);
                s.detail = detail;
                if still {
                    (s.role, s.glow) = (Role::Text, None);
                }
                r.cut_left(8.0);
                let icon = r.cut_left(34.0).center(32.0, 32.0);
                r.cut_left(10.0);
                ui.icon_button(r.cut_right(30.0).center(28.0, 28.0), g::CLOSE, tr("Dismiss"), away);
                let (mut w, mut left) = (56.0, r.right() - 6.0 - ui.p.measure(&when, 11.5, 400).ceil());
                ui.right(&when, rect(r.right() - w - 4.0, r.y + 8.0, w, 16.0), 11.5, 400, c.faint);
                // The icon of a module does not say which app it speaks for. Without other words the second line does.
                if notice.is_some() && !body.is_empty() {
                    let end = r.right() - 4.0 - ui.p.measure(&when, 11.5, 400).ceil() - 2.0;
                    let from = (ui.p.measure(app, 11.5, 400).ceil() + 2.0).min(120.0);
                    ui.right("·", rect(end - 10.5, r.y + 8.0, 8.0, 16.0), 11.5, 400, c.faint);
                    ui.right(app, rect(end - 10.0 - from, r.y + 8.0, from, 16.0), 11.5, 400, c.faint);
                    left = end - 10.0 - from;
                    w = w.max(r.right() - 4.0 - left);
                }
                // A small sign says that a click opens something.
                if leads {
                    ui.p.icon(g::OPENS, rect(left - 16.0, r.y + 10.5, 11.0, 11.0), 10.5, c.faint);
                    w = w.max(r.right() - 4.0 - (left - 16.0));
                }
                ui.text(title, rect(r.x, r.y + 6.0, r.w - w - 8.0, 20.0), 13.0, 600, c.text);
                let answer = notice.and_then(|(at, n)| st.answering(at, n));
                let before = answer.and_then(|(_, b)| said(sh, b, r.w));
                let before = before.or_else(|| whole(st, sh, e, r.w).filter(|_| answer.is_none()));
                let (body, high) = match before {
                    Some(s) => s,
                    None if body.is_empty() => (app.clone(), WORDS),
                    None => (body.replace('\n', " "), WORDS),
                };
                below += high - WORDS;
                ui.p.text(&body, rect(r.x, r.y + 25.0, r.w, high), smooth_compose::TextStyle { size: 12.0, weight: 400, align: Align::Left, color: c.dim, wrap: true });
                if let Some(n) = note {
                    ui.sender(n, icon);
                }
                if let Some((at, n)) = notice {
                    super::module::sender(ui, n, icon);
                    super::module::notice_buttons(ui, sh, at, n, rect(r.x, below, r.w, 26.0), r.w);
                }
                if let Some((f, b)) = answer {
                    let mut line = rect(r.x, below + 34.0, r.w, 34.0);
                    let sent = st.sent.get(&f);
                    let send = line.cut_right(34.0);
                    line.cut_right(6.0);
                    if sent.is_some_and(|s| s.ask.is_some()) || st.draft(f).trim().is_empty() {
                        ui.p.icon(g::SEND, send, 15.0, c.faint);
                    } else {
                        ui.icon_button(send, g::SEND, tr("Send"), Act::Submit(f));
                    }
                    ui.field(line, f, b.field.as_ref().map_or("", |f| &f.label), None, 13.0);
                    if let Some(why) = sent.and_then(|s| s.why.as_ref()) {
                        ui.text(why, rect(line.x + 2.0, line.bottom() + 3.0, r.w - 2.0, 16.0), 11.5, 400, c.bad);
                    }
                }
            }
            ui.button(a.center(170.0, 28.0), None, tr("Clear everything"), Kind::Quiet, Act::NotesClear);
        }
    }
}

/// When it is, as it looks from this day.
fn when(st: &State, p: &Planned) -> String {
    if p.all_day {
        tr("All day").to_string()
    } else if p.start < st.day.at(0) {
        format!("– {}", st.clock(minutes(p.end)))
    } else {
        st.clock(minutes(p.start))
    }
}

fn calendar(ui: &mut Ui, mut a: Rect, shape: &Shape) {
    let (st, c) = (ui.st, ui.c);
    let month = shape.month;
    let today = st.today();
    let mut head = a.cut_top(34.0);
    let step = |n: i64| Act::Day(if month { st.day.add_months(n as i32) } else { st.day.add(n * 7) });
    ui.icon_button(head.cut_right(30.0).center(28.0, 28.0), g::RIGHT, tr("Later"), step(1));
    ui.icon_button(head.cut_right(30.0).center(28.0, 28.0), g::LEFT, tr("Earlier"), step(-1));
    if st.day != today {
        ui.button(head.cut_right(68.0).inset(2.0, 3.0), None, tr("Today"), Kind::Normal, Act::Day(today));
    }
    let title = smooth_core::i18n::month_year(st.day);
    let w = ui.p.measure(&title, 14.0, 600) + 34.0;
    let mut t = head.cut_left(w);
    // Without the room for a month there is nothing to choose.
    if month == st.cfg.home.month {
        ui.spot(t.inset(-4.0, 3.0), tr("Whole month"), 9.0, Act::Month).role = Role::Toggle(month);
        ui.p.icon(g::DOWN, t.cut_right(20.0), 10.0, c.dim);
    }
    ui.text(&title, t, 14.0, 600, c.text);

    let (first, weeks) = if month { st.weeks() } else { (st.day.week_start(st.cfg.general.week_starts_monday), 1) };
    let names = a.cut_top(22.0).columns(7, 4.0);
    for (i, r) in names.into_iter().enumerate() {
        ui.center(weekday_short(first.add(i as i64).weekday()).trim_end_matches('.'), r, 11.5, 400, c.faint);
    }
    for week in 0..weeks {
        for (i, r) in a.cut_top(WEEK).inset(0.0, 1.0).columns(7, 4.0).into_iter().enumerate() {
            let d = first.add(week * 7 + i as i64);
            let on = d == st.day;
            let other = month && d.m != st.day.m;
            let q = r.center(36.0, 36.0);
            if on {
                ui.p.fill(q, 12.0, c.accent);
            } else if d == today {
                ui.p.stroke(q, 12.0, 1.5, c.accent);
            }
            let col = if on {
                c.on_accent
            } else if other {
                c.faint
            } else {
                c.text
            };
            ui.center(&d.d.to_string(), rect(q.x, q.y - 1.0, q.w, q.h - 4.0), 13.5, 600, col);
            let plans = st.agenda(d);
            let n = plans.len().min(DOTS);
            let dot = if on { c.on_accent } else { c.accent.alpha(if other { 0.45 } else { 1.0 }) };
            for k in 0..n {
                ui.p.circle(q.cx() + (k as f32 - (n as f32 - 1.0) / 2.0) * 5.0, q.bottom() - 6.5, 1.7, dot);
            }
            let s = ui.spot(q, &long_date(d), 12.0, Act::Day(d));
            s.role = Role::Radio(on);
            s.detail = plans.iter().take(DOTS).map(|p| p.title.as_str()).collect::<Vec<_>>().join(", ");
        }
    }
    a.cut_top(8.0);
    let list = st.agenda(st.day);
    let mut b = a.cut_top(lines(st, shape) as f32 * LINE);
    if list.is_empty() {
        ui.text(tr("Nothing planned"), b.cut_top(LINE).inset(4.0, 0.0), 13.0, 400, c.dim);
    }
    // One of them may have gone since somebody turned to these.
    let from = if st.further < list.len() { st.further } else { 0 };
    let page = &list[from..list.len().min(from + shape.lines)];
    let time = page.iter().map(|p| ui.p.measure(&when(st, p), 12.5, 600).ceil() + 10.0).fold(62.0, f32::max);
    for (i, p) in page.iter().enumerate() {
        let mut r = b.cut_top(LINE).inset(0.0, 2.0);
        ui.p.fill(r, 11.0, c.card);
        let past = if p.all_day { st.day < today } else { p.end.max(p.start) < st.now };
        let when = when(st, p);
        let s = ui.spot(r, &format!("{when}. {}", p.title), 11.0, p.open.clone().map_or(Act::None, Act::Ask));
        s.detail = p.place.clone();
        if p.open.is_none() {
            (s.role, s.glow) = (Role::Text, None);
        }
        ui.p.fill(rect(r.x + 7.0, r.y + 8.0, 3.0, r.h - 16.0), 1.5, if past { c.faint } else { c.accent });
        r.cut_left(18.0);
        ui.text(&when, r.cut_left(time), 12.5, 600, c.dim);
        let delete = p.own.map(Act::EventDelete).or_else(|| p.delete.clone().map(Act::Ask));
        if let Some(act) = delete {
            ui.icon_button(r.cut_right(32.0).center(26.0, 26.0), g::CLOSE, tr("Delete"), act).detail = p.title.clone();
        }
        // The way to the others stands in the last line.
        if i + 1 == page.len() && list.len() > shape.lines {
            let next = from + page.len();
            let q = r.cut_right(44.0).center(38.0, 26.0);
            if next < list.len() {
                let more = format!("+{}", list.len() - next);
                ui.button(q, None, &more, Kind::Normal, Act::Further(next)).label = format!("{more} {}", tr("more"));
            } else {
                ui.icon_button(q.center(26.0, 26.0), g::BACK, tr("Back"), Act::Further(0));
            }
        }
        let r = rect(r.x, r.y, r.w - 8.0, r.h);
        let w = ui.p.measure(&p.title, 13.0, 400).min(r.w);
        ui.text(&p.title, r, 13.0, 400, if past { c.dim } else { c.text });
        if !p.place.is_empty() && r.w - w > 60.0 {
            ui.text(&p.place, rect(r.x + w + 10.0, r.y, r.w - w - 10.0, r.h), 12.0, 400, c.faint);
        }
    }
    a.cut_top(8.0);
    let hint = if st.day == today { tr("Add to today: lunch 13:00") } else { tr("Add to this day: lunch 13:00") };
    let field = a.cut_top(40.0);
    ui.field(field, Field::Agenda, &hint.replace("13:00", &st.clock(13 * 60)), Some(g::ADD), 13.0);
    if let Some(why) = st.not_added() {
        ui.text(why, rect(field.x + 14.0, field.bottom() + 2.0, field.w - 14.0, 16.0), 11.5, 400, c.bad);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mantel_protocol::json;
    use smooth_core::config::Config;
    use smooth_core::date::Date;
    use smooth_core::ext::News;

    fn state(events: usize) -> State {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Config::default(), look);
        // Six weeks, from Monday on.
        st.day = Date::new(2026, 8, 31);
        st.now = st.day.at(600);
        st.track = Some(smooth_platform::media::Track {
            app: String::new(),
            title: "Northern Lights".into(),
            artist: String::new(),
            cover: None,
            playing: false,
            position: 0.0,
            duration: 0.0,
            at: std::time::Instant::now(),
            can_next: false,
            can_prev: false,
            can_seek: false,
            sources: 1,
        });
        st.ext.hear(News::On([("demo".to_string(), "Demo".to_string())].into()));
        let all: Vec<_> = (0..events).map(|i| json!({ "id": i.to_string(), "title": format!("Event {i}"), "start": format!("2026-08-31T1{i}:00"), "end": format!("2026-08-31T1{i}:30"), "action": { "command": "open" }, "delete": { "command": "delete" } })).collect();
        st.ext.hear(News::Days("demo".into(), smooth_core::days::read(&json!({ "from": "2026-08-01", "until": "2026-10-01", "events": all }))));
        st
    }
    fn on(w: f32, h: f32) -> Ctx {
        Ctx { apps: 4, monitor: 0, w, h }
    }

    #[test]
    fn everything_fits_on_the_screen() {
        for (w, h, wide, month) in
            [(1920.0, 1080.0, false, true), (1366.0, 768.0, true, true), (1536.0, 864.0, true, true), (900.0, 1000.0, false, true), (800.0, 768.0, false, false), (1280.0, 500.0, true, false)]
        {
            for (events, media) in [(0, true), (2, false), (9, true)] {
                let mut st = state(events);
                st.track.take_if(|_| !media);
                let s = shape(&st, on(w, h));
                assert_eq!((s.wide, s.month), (wide, month), "{w} {h}");
                let full = calendar_height(if s.month { 6 } else { 1 }, lines(&st, &s));
                let (sw, sh) = size(&st, on(w, h));
                assert!(sw <= w - 24.0 && sh <= h - 24.0, "{w} {h}: {sw} {sh}");
                let music = if media { MEDIA } else { 0.0 };
                let above = if s.wide { 0.0 } else { music + TIMER + TABS + s.list };
                assert!(sh + 0.1 >= HEAD + above + full, "{w} {h}, {events} events: something is cut off");
            }
        }
        // A week is as low as it was before, and without the calendar nothing is beside anything.
        let mut st = state(0);
        st.cfg.home.month = false;
        assert_eq!(size(&st, on(1920.0, 1080.0)), (W, HEAD + MEDIA + TIMER + TABS + LIST + calendar_height(1, 1)));
        st.cfg.home.calendar = false;
        assert_eq!(size(&st, on(1366.0, 768.0)).0, W);
        // Room for why an event could not be added.
        let mut st = state(9);
        let high = size(&st, on(1920.0, 1080.0)).1;
        st.ext.hear(News::Days("demo".into(), smooth_core::days::read(&json!({ "from": "2026-08-01", "until": "2026-10-01", "events": [], "add": { "command": "add" } }))));
        let low = size(&st, on(1920.0, 1080.0)).1;
        assert_eq!(high - low, (LINES - 1) as f32 * LINE);
        st.drafts.insert(Field::Agenda, smooth_core::edit::TextBox::new("lunch 13:00"));
        let ask = st.send_event().unwrap();
        st.event_sent(&ask, &mantel_protocol::Outcome::unavailable("There is no internet."));
        assert_eq!(size(&st, on(1920.0, 1080.0)).1 - low, WHY);
    }

    #[test]
    fn all_events_of_a_day_can_be_reached_opened_and_deleted() {
        use smooth_compose::Gfx;
        use windows::Win32::System::WinRT::*;
        let _queue = unsafe {
            let _ = RoInitialize(RO_INIT_SINGLETHREADED);
            CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }).unwrap()
        };
        let gfx = Gfx::new().unwrap();
        let mut st = state(9);
        let out = |st: &State| {
            let ctx = on(1366.0, 768.0);
            let (w, h) = size(st, ctx);
            let mut out = Out::default();
            gfx.offscreen(w as u32, h as u32, 1.0, |p| {
                let mut ui = Ui::new(p, st, ctx);
                draw(&mut ui);
                out = ui.out;
            })
            .unwrap();
            out
        };
        let mut met = vec![];
        for left in [Some("+5 more"), Some("+1 more"), None] {
            let o = out(&st);
            let asks = |c: &str| o.spots.iter().filter_map(|s| if let Act::Ask(a) = &s.act { (a.command == c).then(|| a.label.clone()) } else { None }).collect::<Vec<_>>();
            assert_eq!(asks("delete"), asks("open").iter().map(|t| format!("Delete: {t}")).collect::<Vec<_>>());
            met.extend(asks("open"));
            let further = o.spots.iter().find(|s| matches!(s.act, Act::Further(_))).unwrap();
            assert_eq!(further.label, left.unwrap_or("Back"));
            let Act::Further(n) = further.act else { panic!() };
            st.further = n;
        }
        assert_eq!((met, st.further), ((0..9).map(|i| format!("Event {i}")).collect(), 0));

        // Dots can be heard, too, and every day of the six weeks is there.
        let o = out(&st);
        let days: Vec<_> = o.spots.iter().filter(|s| matches!(s.role, Role::Radio(_)) && matches!(s.act, Act::Day(_))).collect();
        assert_eq!((days.len(), days.iter().filter(|d| !d.detail.is_empty()).count()), (42, 1));
        assert!(o.spots.iter().all(|s| !s.label.is_empty()));
    }
}
