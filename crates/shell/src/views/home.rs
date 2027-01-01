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
use smooth_core::i18n::{capital, comma, pair, tr, weekday_short};
use smooth_core::notices::Entry;
use smooth_core::stash::StashKind;
use smooth_core::{rect, Rect};

const W: f32 = 456.0;
const PAD: f32 = 18.0;
/// The list under the tabs, with three notifications in it, and with six.
const LIST: f32 = 186.0;
const LIST_MOST: f32 = 406.0;
/// The least of a list that is still of use.
const LEAST: f32 = 96.0;
/// With the calendar beside the rest, and the gap between the two.
const WIDE: f32 = 2.0 * W - 2.0 * PAD + GAP;
const GAP: f32 = 24.0;
/// The parts of the panel, each with the gap below it.
const HEAD: f32 = PAD + 50.0 + 12.0;
const MEDIA: f32 = 116.0 + 10.0;
const TIMER: f32 = 52.0 + 10.0;
const TABS: f32 = 36.0 + 10.0;
/// Below the list that belongs to them.
const UNDER: f32 = 10.0;
const WEEK: f32 = 40.0;
/// One event, and so many of a day at once. The others are found by scrolling.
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
fn has_lyrics(st: &State) -> bool {
    st.cfg.pill.lyrics && st.music().is_some()
}
/// The tab on show; the chosen one may have been switched off.
fn tab(st: &State) -> Option<Tab> {
    // The words have their button where the song is.
    if st.tab == Tab::Lyrics && has_lyrics(st) {
        return Some(Tab::Lyrics);
    }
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
    /// Always so many weeks as the longest month has.
    fixed: bool,
}
/// The switch between the lists, if there are several, with the gap below it.
fn switch(st: &State) -> f32 {
    if tabs(st).len() > 1 {
        TABS
    } else {
        0.0
    }
}
/// Room for the line that says why an event was not added.
fn why(st: &State) -> f32 {
    if st.not_added().is_some() {
        WHY
    } else {
        0.0
    }
}
/// How tall the list has to be for all that waits there. The same for every tab, so that they stay where they are when
/// another one is chosen. What was copied is always a lot, and has a window of its own.
fn needs(st: &State) -> f32 {
    let of = |t: &Tab| match t {
        Tab::Todo => st.todos.len() as f32 * row_height(t) + 42.0,
        Tab::Notes => {
            let rows = st.note_rows();
            let buttons = |r: &&NoteRow| matches!(&st.history[r.i], Entry::Module { at, .. } if st.notice(at).is_some_and(|n| !n.buttons.is_empty()));
            rows.len() as f32 * NOTE + rows.iter().filter(buttons).count() as f32 * ROW + CLEAR
        }
        _ => 0.0,
    };
    tabs(st).iter().map(of).fold(0.0, f32::max)
}
fn shape(st: &State, ctx: Ctx) -> Shape {
    let h = &st.cfg.home;
    let room = crate::layout::room(st, ctx);
    let tabs = tab(st).is_some();
    let above = if h.media { MEDIA } else { 0.0 } + if h.timer { TIMER } else { 0.0 } + if tabs { switch(st) + UNDER } else { 0.0 };
    let list = if tabs { LIST } else { 0.0 };
    let below = |month, lines| if h.calendar { calendar_height(if month { 6 } else { 1 }, lines) } else { 0.0 };
    let as_ever = Shape { wide: false, month: h.month, list: LIST, lines: LINES, fixed: false };
    let high = HEAD + above + list + below(h.month, LINES);
    if !h.calendar || high <= room {
        // A longer list leaves the bar free, and a little air above the panel.
        let spare = room - crate::layout::strip(st) - 16.0 - high;
        return Shape { list: needs(st).min(LIST_MOST).min(LIST + spare).max(LIST), ..as_ever };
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
        y += switch(st) + s.list + UNDER;
    }
    let mut below = 0.0;
    if h.calendar {
        below = calendar_height(if s.month { st.weeks().1 } else { 1 }, lines(st, &s)) + why(st);
    }
    let (w, y) = if s.wide { (WIDE, below.max(y + PAD - 10.0)) } else { (W, y + below) };
    (w, (HEAD + y).min(crate::layout::room(st, ctx)))
}

pub fn player_size(st: &State) -> (f32, f32) {
    (W, PAD * 2.0 + 116.0 + if tab(st) == Some(Tab::Lyrics) { 10.0 + LIST } else { 0.0 })
}
pub fn draw_player(ui: &mut Ui) {
    let mut a = ui.p.area().inset(PAD, PAD);
    media(ui, a.cut_top(116.0));
    a.cut_top(10.0);
    if tab(ui.st) == Some(Tab::Lyrics) {
        match rows(ui.st, &Tab::Lyrics) {
            0 => no_words(ui, a),
            n => ui.out.body = Some((a, n as f32 * row_height(&Tab::Lyrics))),
        }
    }
}
fn no_words(ui: &mut Ui, list: Rect) {
    let st = ui.st;
    // Until there is an answer it only says whose words they are going to be.
    let title = if st.lyrics.is_some() { tr("No lyrics for this song") } else { st.track.as_ref().map_or("", |t| &t.title) };
    ui.empty(list, g::TEXT, title, tr("They come from lrclib.net"));
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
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
    let mut date = capital(&st.long_date(st.today()));
    if let Some(d) = st.second(st.today()) {
        date += &format!(" · {}", d.full);
    }
    ui.text(&date, rect(head.x, head.y + 28.0, head.w, 18.0), 12.5, 400, c.dim);

    let (h, shape) = (&st.cfg.home, shape(st, ui.ctx));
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
        // A single list needs no switch above it.
        if switch(st) > 0.0 {
            let items: Vec<_> = tabs(st)
                .into_iter()
                .map(|t| {
                    let (name, n) = match &t {
                        Tab::Module(at) => (st.ext.tab(at).map_or("", |t| &t.title), 0),
                        Tab::Stash => (tr("Stash"), 0),
                        Tab::Todo => (tr("To do"), st.todos.iter().filter(|t| !t.done).count()),
                        Tab::Notes => (tr("Notifications"), st.unread()),
                        Tab::Lyrics => (tr("Lyrics"), 0),
                    };
                    (if n > 0 { format!("{name}  {n}") } else { name.to_string() }, t == on, Act::Tab(t))
                })
                .collect();
            ui.segments(a.cut_top(36.0), &items);
            a.cut_top(TABS - 36.0);
        }
        let mut list = a.cut_top(if shape.wide { a.h } else { shape.list });
        a.cut_top(10.0);
        if on == Tab::Todo {
            ui.field(list.cut_bottom(36.0), Field::Todo, tr("Add a to-do"), Some(g::ADD), 13.0);
            list.cut_bottom(6.0);
        }
        let rows = rows(st, &on);
        if on == Tab::Notes && rows > 0 {
            ui.button(list.cut_bottom(28.0).center(170.0, 28.0), None, tr("Clear everything"), Kind::Quiet, Act::NotesClear);
            list.cut_bottom(CLEAR - 28.0);
        }
        if on == Tab::Stash && rows > 0 {
            // The two buttons wait below the rows, and only the rows scroll: at the end of a long list
            // they would be a scroll away.
            let foot = list.cut_bottom(28.0);
            if let [more, clear] = foot.center(foot.w.min(340.0), 28.0).columns(2, 8.0)[..] {
                ui.button(more, None, tr("Show everything"), Kind::Quiet, Act::Open(What::Clips));
                ui.button(clear, None, tr("Clear everything"), Kind::Quiet, Act::StashClear);
            }
            list.cut_bottom(6.0);
        }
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
                Tab::Lyrics => no_words(ui, list),
            }
        } else {
            ui.out.body = Some((list, tall(st, ui.p.shared(), &on, list.w)));
        }
    }
    if h.calendar {
        calendar(ui, if shape.wide { beside } else { a }, &shape);
    }
}

/// How many weeks the calendar of the clock shows: always as many as the longest month has, so that it stays as it is while
/// one turns its leaves.
const WEEKS: i64 = 6;
fn month_shape(st: &State, ctx: Ctx) -> Shape {
    let most = ((crate::layout::room(st, ctx) - PAD - calendar_height(WEEKS, 0) - why(st)) / LINE).max(1.0) as usize;
    Shape { wide: false, month: true, list: 0.0, lines: most.min(LINES), fixed: true }
}
pub fn month_size(st: &State, ctx: Ctx) -> (f32, f32) {
    (384.0, PAD + calendar_height(WEEKS, lines(st, &month_shape(st, ctx))) + why(st))
}
/// The month on its own, for the clock.
pub fn month(ui: &mut Ui) {
    let a = ui.p.area().inset(PAD, PAD);
    let shape = month_shape(ui.st, ui.ctx);
    calendar(ui, a, &shape);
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
    let idx = smooth_core::tasks::media_app(source, &apps)?;
    Some(Act::Launch(st.apps[idx].id.clone()))
}

/// The name of a program that plays. Some go by a file, others by a number.
pub fn player_name(st: &State, source: &str) -> String {
    match player_target(st, source) {
        Some(Act::App(id) | Act::Launch(id)) => st.app_name(&id),
        _ => st.app_name(source),
    }
}

fn media(ui: &mut Ui, r: Rect) {
    let (st, c) = (ui.st, ui.c);
    let Some(t) = &st.track else { return };
    let tint = music_color(st);
    let open = player_target(st, &t.app).map(|act| match act {
        Act::App(id) => Act::Playing(id),
        other => other,
    });
    ui.wash(r, 18.0, tint, 0.07);
    let mut a = r.inset(12.0, 12.0);
    let cover = a.cut_left(92.0);
    match &st.cover {
        Some(k) => ui.p.image(&k.1, cover, 13.0, 1.0),
        None => {
            ui.plate(cover, 13.0, c.track);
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
        use smooth_platform::media::Cmd;
        // With a dot for each, one goes straight to the right one. A long row of them says nothing.
        let dots = if t.sources <= 5 { t.sources } else { 0 };
        let b = top.cut_right((dots as f32 * 13.0).max(30.0));
        ui.icon_button(rect(b.cx() - 14.0, b.y - 3.0, 28.0, 28.0), g::CAST, tr("Another player"), Act::Media(Cmd::Source(t.source.map_or(0, |i| (i + 1) % t.sources))));
        for i in 0..dots {
            let r = rect(b.cx() + (i as f32 - dots as f32 / 2.0) * 13.0, b.y + 25.0, 13.0, 15.0);
            let on = t.source == Some(i);
            ui.p.circle(r.cx(), r.cy(), if on { 3.0 } else { 2.5 }, if on { c.text } else { c.faint });
            let who = st.players.get(i).filter(|_| st.players.len() == t.sources).map(|p| player_name(st, &p.app));
            let s = ui.spot(r, who.as_deref().unwrap_or(tr("Another player")), 6.5, Act::Media(Cmd::Source(i)));
            s.role = Role::Toggle(on);
            s.tip = who;
        }
        top.cut_right(6.0);
    }
    if has_lyrics(st) {
        let on = tab(st) == Some(Tab::Lyrics);
        let b = top.cut_right(34.0);
        let b = rect(b.x, b.y - 3.0, 28.0, 28.0);
        if on {
            ui.p.fill(b, 14.0, tint.alpha(0.3));
        }
        let back = tabs(st).first().cloned().unwrap_or_default();
        ui.icon_button(b, g::TEXT, tr("Lyrics"), Act::Tab(if on { back } else { Tab::Lyrics })).role = Role::Toggle(on);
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
        // A song runs from left to right in every language.
        let mut ends = [now, t.duration].map(|s| countdown(s as i64));
        let w = ui.p.measure(&ends[1], 11.5, 400) + 10.0;
        if st.rtl {
            ends.reverse();
        }
        let mut row = rect(a.x, a.y + 3.0, a.w, 14.0);
        ui.text(&ends[0], row.cut_left(w), 11.5, 400, c.dim);
        ui.right(&ends[1], row.cut_right(w), 11.5, 400, c.dim);
        let line = row;
        let bar = rect(line.x, line.cy() - 2.0, line.w, 4.0);
        let v = (now / t.duration) as f32;
        ui.p.fill(bar, 2.0, c.track);
        ui.p.fill(ui.fixed(rect(bar.x, bar.y, (bar.w * v).max(4.0), 4.0), bar), 2.0, tint);
        if t.can_seek {
            ui.p.circle(ui.fixed(rect(bar.x + bar.w * v, bar.y, 0.0, 4.0), bar).x, bar.cy(), 5.0, tint.mix(c.text, 0.3));
            let s = ui.spot(line, tr("Position"), 0.0, Act::Slide(Slide::Seek));
            s.role = Role::Slider;
            s.glow = None;
            s.value = v;
        }
    }
    use smooth_platform::media::Cmd;
    transport_keys(ui, keys.cut_left(128.0), t.playing, t.can_prev.then_some(Cmd::Prev), Some(Cmd::Toggle), t.can_next.then_some(Cmd::Next));
    keys.cut_left(18.0);
    loudness(ui, keys, &t.app);
}

/// The volume of the program that plays, not of the computer.
fn loudness(ui: &mut Ui, mut r: Rect, source: &str) {
    let (st, c) = (ui.st, ui.c);
    let app = st.apps.iter().find(|a| a.id.eq_ignore_ascii_case(source));
    let windows = st.wins.iter().flat_map(|w| [w.aumid.as_str(), st.owner.get(&w.hwnd).map_or("", String::as_str)].map(|id| (id, w.exe.as_str())));
    let programs = windows.chain(app.map(|a| (a.id.as_str(), a.target.as_str())));
    let mixer = &st.sound.sessions;
    let found = smooth_core::tasks::media_audio(source, mixer.iter().map(|s| s.exe.as_str()), programs, app.map_or("", |a| a.place.trim_end_matches('\\')));
    let Some(s) = found.and_then(|exe| mixer.iter().find(|s| s.exe == exe)) else { return };
    let (name, v) = (player_name(st, source), if s.muted { 0.0 } else { s.volume.clamp(0.0, 1.0) });
    let icon = ui.icon_button(
        r.cut_left(28.0).center(28.0, 28.0),
        if s.muted { g::MUTE } else { super::bar::loud(v) },
        &format!("{} {name}", if s.muted { tr("Unmute") } else { tr("Mute") }),
        Act::MuteApp(s.exe.clone(), !s.muted),
    );
    icon.role = Role::Toggle(s.muted);
    // No higher than this, or `input` takes it for a thick slider and the handle runs ahead of the pointer.
    let line = rect(r.x + 4.0, r.cy() - 13.0, r.w - 10.0, 26.0);
    let bar = rect(line.x, line.cy() - 2.0, line.w, 4.0);
    ui.p.fill(bar, 2.0, c.track);
    ui.p.fill(rect(bar.x, bar.y, (bar.w * v).max(4.0), 4.0), 2.0, c.dim);
    ui.p.circle(bar.x + bar.w * v, bar.cy(), 5.0, c.text);
    let spot = ui.spot(line, &pair(tr("Volume"), &name), 0.0, Act::Slide(Slide::App(s.exe.clone())));
    (spot.role, spot.glow, spot.value) = (Role::Slider, None, v);
    spot.tip = Some(format!("{name}{}{}", smooth_core::i18n::comma(), super::bar::percent(v)));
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
    // They point along the song, so they stay in their order.
    let [p, k, n] = [0.0, 48.0, 96.0].map(|x| ui.fixed(rect(m.x + x, m.y, 32.0, 32.0), m));
    if let Some(cmd) = prev {
        ui.icon_button(p, g::PREV, tr("Previous"), Act::Media(cmd));
    }
    if let Some(cmd) = toggle {
        ui.p.circle(k.cx(), k.cy(), 16.0, c.text);
        let ink = match c.edge {
            Some(_) => c.solid,
            None if c.dark => smooth_core::color::rgb(0x111114),
            None => smooth_core::color::Color::WHITE,
        };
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
        let (time, full) = t.shown();
        let ring = a.cut_left(34.0);
        ui.p.ring(ring.cx(), ring.cy(), 13.0, 3.2, full, c.accent, c.track);
        a.cut_left(10.0);
        ui.text(&time, a.cut_left(86.0), 20.0, 600, c.text);
        ui.icon_button(a.cut_right(34.0), g::CLOSE, tr("End"), Act::TimerStop);
        a.cut_right(4.0);
        let (gl, l) = if t.paused.is_some() { (g::PLAY, tr("Resume")) } else { (g::PAUSE, tr("Pause")) };
        ui.icon_button(a.cut_right(34.0), gl, l, Act::TimerPause);
        let what = match t {
            t if t.focus => tr("Focus: alerts are quiet"),
            t if t.counts_up() => tr("Stopwatch"),
            _ => tr("Timer"),
        };
        ui.text(what, a, 12.5, 400, c.dim);
        return;
    }
    let label = format!("{} {}", tr("Focus"), st.cfg.home.focus_minutes);
    let focus = a.cut_right((ui.p.measure(&label, 13.0, 600) + 40.0).max(118.0));
    ui.button(focus, Some(g::FOCUS), &label, Kind::Primary, Act::Focus);
    a.cut_right(8.0);
    // A time that was typed can be started without Enter too, and has more room.
    if st.drafts.get(&Field::Timer).is_some_and(|t| !t.composing() && smooth_core::quickadd::duration(&t.text).is_some()) {
        ui.icon_button(a.cut_right(34.0), g::PLAY, tr("Set a timer"), Act::Submit(Field::Timer));
    } else {
        for n in st.cfg.home.timers.into_iter().rev() {
            let label = format!("{n} {}", tr("min"));
            let w = (ui.p.measure(&label, 13.0, 600) + 24.0).max(55.0);
            ui.button(a.cut_right(w), None, &label, Kind::Normal, Act::Timer(n * 60)).label = format!("{} {label}", tr("Timer"));
            a.cut_right(6.0);
        }
    }
    ui.spot(a, tr("Set a timer"), 10.0, Act::Field(Field::Timer)).role = Role::Field;
    ui.icon_button(a.cut_left(24.0).center(28.0, 28.0), g::TIMER, tr("Stopwatch"), Act::Stopwatch).tip = Some(tr("Stopwatch").into());
    a.cut_left(4.0);
    ui.edit(a, Field::Timer, tr("Timer: 1h 30…"), 13.0);
}

fn rows(st: &State, t: &Tab) -> usize {
    match t {
        Tab::Module(_) => 0,
        Tab::Stash => st.stash.items.len(),
        Tab::Todo => st.todos.len(),
        Tab::Lyrics => st.lyrics.as_ref().map_or(0, |l| l.len()),
        Tab::Notes => st.note_rows().len(),
    }
}
/// A notification, and one with buttons below it.
const NOTE: f32 = 62.0;
/// The words of a notification: two lines, or what was said before while an answer is being written.
const WORDS: f32 = 32.0;
const SAID: f32 = 66.0;
/// What the buttons of one add, and the button below all of them that takes them away.
const ROW: f32 = 36.0;
const CLEAR: f32 = 34.0;
/// Beside the words of the newest of a sender: the way to the others.
fn beside(r: &NoteRow) -> f32 {
    if r.group.is_some() {
        60.0
    } else {
        0.0
    }
}
/// Beside the words are the icon and the cross.
const BESIDE: f32 = 82.0;
fn entry_height(st: &State, sh: &Shared, e: &Entry, w: f32) -> f32 {
    let shut = || NOTE - WORDS + whole(st, sh, e, w - BESIDE).map_or(WORDS, |s| s.1);
    let Entry::Module { at, .. } = e else { return shut() };
    let Some(n) = st.notice(at).filter(|n| !n.buttons.is_empty()) else { return shut() };
    let Some((f, b)) = st.answering(at, n) else { return shut() + ROW };
    let words = said(sh, b, w - BESIDE).map_or(WORDS, |s| s.1);
    let why = st.sent.get(&f).is_some_and(|s| s.why.is_some());
    NOTE - WORDS + words + ROW + 42.0 + if why { 20.0 } else { 0.0 }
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
        Tab::Notes => st.note_rows().iter().map(|r| entry_height(st, sh, &st.history[r.i], w - beside(r))).sum(),
        t => rows(st, t) as f32 * row_height(t),
    }
}
fn row_height(t: &Tab) -> f32 {
    match t {
        Tab::Module(_) => 0.0,
        Tab::Stash => 46.0,
        Tab::Todo => 36.0,
        Tab::Notes => NOTE,
        Tab::Lyrics => 34.0,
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
    let on = tab(st);
    // What is in a tab scrolls first, if it does, and the day after that.
    let w = ui.p.area().w;
    let scrolls = match &on {
        Some(Tab::Module(at)) => super::module::tab_height(ui, at, w) > 0.0,
        Some(t) => rows(st, t) > 0,
        None => false,
    };
    if ui.pane >= scrolls as usize {
        return day(ui);
    }
    let Some(t) = on else { return };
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
                let s = ui.spot(hit, &pair(tr("Copy"), &title), 12.0, Act::StashCopy(i.id));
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
                    ui.p.verbatim(|| ui.text(&title, r, 13.0, 400, c.text));
                } else {
                    ui.p.verbatim(|| ui.text(&title, rect(r.x, r.y + 5.0, r.w, 20.0), 14.0, 600, c.text));
                    ui.text(&sub, rect(r.x, r.y + 24.0, r.w, 16.0), 11.5, 400, c.dim);
                }
            }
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
        Tab::Lyrics => {
            let now = st.line();
            let seek = st.track.as_ref().is_some_and(|t| t.can_seek);
            for (i, l) in st.lyrics.iter().flat_map(|l| l.iter()).enumerate() {
                let r = a.cut_top(h);
                let words = if l.text.is_empty() { "♪" } else { &l.text };
                if i == now.unwrap_or(0) {
                    ui.out.centre = Some(r);
                }
                if seek {
                    ui.spot(r.inset(0.0, 1.0), words, 10.0, Act::Seek(l.at));
                }
                let (size, weight, color) = if now == Some(i) { (14.5, 600, c.text) } else { (13.5, 400, c.dim) };
                ui.text(words, r.inset(12.0, 0.0), size, weight, color);
            }
        }
        Tab::Notes => {
            let (sh, rows) = (ui.p.shared(), st.note_rows());
            let tall = |r: &NoteRow| entry_height(st, sh, &st.history[r.i], a.w - beside(r));
            if let Some(first) = rows.iter().position(|r| r.open) {
                let open = rows.iter().skip(first).take_while(|r| r.open);
                ui.plate(rect(a.x, a.y + rows[..first].iter().map(tall).sum::<f32>() + 1.0, a.w, open.map(tall).sum::<f32>() - 2.0), 12.0, c.card);
            }
            for row in &rows {
                let (e, side) = (&st.history[row.i], beside(row));
                let mut r = a.cut_top(entry_height(st, sh, e, a.w - side));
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
                    false if st.is_whole(e) || all(st, sh, e, r.w - side - BESIDE).is_some_and(|a| a.1 > WORDS + 1.0) => Act::Unfold(e.clone()),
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
                let from = note.map_or_else(|| app.clone(), |n| n.whole_sender());
                let s = ui.spot(hit, &pair(from, format!("{title}. {body}")), 12.0, act);
                s.detail = detail;
                s.alt = note.and_then(|n| super::cards::about(st, n, false)).unwrap_or(Act::None);
                if still {
                    (s.role, s.glow) = (Role::Text, None);
                }
                r.cut_left(8.0);
                let icon = r.cut_left(34.0).center(32.0, 32.0);
                r.cut_left(10.0);
                let close = r.cut_right(30.0).center(28.0, 28.0);
                if row.open || row.behind.is_empty() {
                    ui.icon_button(close, g::CLOSE, tr("Dismiss"), away);
                } else {
                    ui.icon_button(close, g::CLOSE, tr("Dismiss all"), Act::NotesDismiss(std::iter::once(e).chain(&row.behind).cloned().collect()));
                }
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
                ui.headline(title, note.and_then(|n| n.source.as_deref()), rect(r.x, r.y + 6.0, r.w - w - 8.0, 20.0), 13.0);
                let answer = notice.and_then(|(at, n)| st.answering(at, n));
                let mut words = rect(r.x, r.y + 25.0, r.w, WORDS);
                if let Some(from) = &row.group {
                    let b = words.cut_right(side);
                    let b = rect(b.x + 4.0, b.y + 3.0, side - 6.0, 24.0);
                    let label = if row.open { tr("Only the newest") } else { tr("Show all of them") };
                    ui.plate(b, 12.0, c.card);
                    ui.p.icon(if row.open { g::UP } else { g::DOWN }, rect(b.right() - 24.0, b.y, 20.0, b.h), 10.0, c.dim);
                    ui.right(&format!("+{}", row.behind.len()), rect(b.x, b.y, b.w - 26.0, b.h), 11.5, 600, c.dim);
                    ui.spot(b, label, 12.0, Act::NoteGroup(from.clone())).detail = app.clone();
                }
                let before = answer.and_then(|(_, b)| said(sh, b, words.w));
                let before = before.or_else(|| whole(st, sh, e, words.w).filter(|_| answer.is_none()));
                let (body, high) = match before {
                    Some(s) => s,
                    None if body.is_empty() => (app.clone(), WORDS),
                    None => (body.replace('\n', " "), WORDS),
                };
                below += high - WORDS;
                words.h = high;
                ui.p.text(&body, words, smooth_compose::TextStyle { size: 12.0, weight: 400, align: Align::Left, color: c.dim, wrap: true });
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
    let (first, weeks) = if month { st.weeks() } else { (st.day.week_start(st.first_day()), 1) };
    let weeks = if shape.fixed { WEEKS } else { weeks };
    let today = st.today();
    ui.out.leaves = Some(rect(a.x, a.y, a.w, 34.0 + 22.0 + weeks as f32 * WEEK));
    let mut head = a.cut_top(34.0);
    let step = |n: i64| Act::Day(st.leaf(n, month));
    ui.icon_button(head.cut_right(30.0).center(28.0, 28.0), g::RIGHT, tr("Later"), step(1));
    ui.icon_button(head.cut_right(30.0).center(28.0, 28.0), g::LEFT, tr("Earlier"), step(-1));
    if st.day != today {
        ui.button(head.cut_right(68.0).inset(2.0, 3.0), None, tr("Today"), Kind::Normal, Act::Day(today));
    }
    let title = st.month_year(st.day);
    let w = ui.p.measure(&title, 14.0, 600) + 34.0;
    let mut t = head.cut_left(w);
    // Without the room for a month there is nothing to choose.
    if !shape.fixed && month == st.cfg.home.month {
        ui.spot(t.inset(-4.0, 3.0), tr("Whole month"), 9.0, Act::Month).role = Role::Toggle(month);
        ui.p.icon(if month { g::UP } else { g::DOWN }, t.cut_right(20.0), 10.0, c.dim);
        head.cut_left(8.0);
    }
    ui.text(&title, t, 14.0, 600, c.text);
    // What the chosen day is called in the second calendar, if that fits.
    if let Some(d) = st.second(st.day).filter(|d| ui.p.measure(&d.full, 12.0, 400) <= head.w) {
        ui.text(&d.full, head, 12.0, 400, c.faint);
    }

    let (from, len) = st.month_of(st.day);
    let names = a.cut_top(22.0).columns(7, 4.0);
    for (i, r) in names.into_iter().enumerate() {
        ui.center(weekday_short(first.add(i as i64).weekday()).trim_end_matches('.'), r, 11.5, 400, c.faint);
    }
    for week in 0..weeks {
        for (i, r) in a.cut_top(WEEK).inset(0.0, 1.0).columns(7, 4.0).into_iter().enumerate() {
            let d = first.add(week * 7 + i as i64);
            let on = d == st.day;
            let other = month && !(0..len).contains(&(d.days() - from.days()));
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
            let mut number = rect(q.x, q.y - 1.0, q.w, q.h - 4.0);
            let mut dots = q.bottom() - 6.5;
            let plans = st.agenda(d);
            let mut detail: Vec<_> = plans.iter().take(DOTS).map(|p| p.title.as_str()).collect();
            // The day of the second calendar goes between the two, so that the month needs no more room.
            let second = st.second(d);
            if let Some(o) = &second {
                number.y -= 4.5;
                dots += 2.5;
                let color = if on || col == c.faint {
                    col
                } else if o.marked(st.cfg.general.second_calendar) {
                    c.accent
                } else {
                    c.dim
                };
                // The first of a month says which one it is.
                let short = if o.first() && ui.p.measure(&o.title, 9.0, 400) <= r.w { &o.title } else { &o.number };
                ui.center(short, rect(r.x, q.y + 18.0, r.w, 12.0), 9.0, 400, color);
                detail.insert(0, &o.full);
            }
            ui.center(&st.day_number(d), number, 13.5, 600, col);
            let n = plans.len().min(DOTS);
            let dot = if on { c.on_accent } else { c.accent.alpha(if other { 0.45 } else { 1.0 }) };
            for k in 0..n {
                ui.p.circle(q.cx() + (k as f32 - (n as f32 - 1.0) / 2.0) * 5.0, dots, 1.7, dot);
            }
            let detail = detail.join(comma());
            let s = ui.spot(q, &st.long_date(d), 12.0, Act::Day(d));
            s.role = Role::Radio(on);
            s.detail = detail;
        }
    }
    a.cut_top(8.0);
    let list = a.cut_top(lines(st, shape) as f32 * LINE);
    match st.agenda(st.day).len() {
        0 => ui.text(tr("Nothing planned"), rect(list.x + 4.0, list.y, list.w - 8.0, LINE), 13.0, 400, c.dim),
        n => ui.out.panes.push(Pane { id: "day".into(), area: list, total: n as f32 * LINE }),
    }
    a.cut_top(8.0);
    let hint = if st.day == today { tr("Add to today: lunch 13:00") } else { tr("Add to this day: lunch 13:00") };
    let field = a.cut_top(40.0);
    ui.field(field, Field::Agenda, &hint.replace("13:00", &st.clock(13 * 60)), Some(g::ADD), 13.0);
    if let Some(why) = st.not_added() {
        ui.text(why, rect(field.x + 14.0, field.bottom() + 2.0, field.w - 14.0, 16.0), 11.5, 400, c.bad);
    }
}

/// Where a row of the list of the day is.
pub fn day_row(w: f32, i: usize) -> Rect {
    rect(0.0, i as f32 * LINE, w, LINE)
}
/// The list of the day, which scrolls when it is long.
pub fn day(ui: &mut Ui) {
    let (st, c, w) = (ui.st, ui.c, ui.p.area().w);
    let list = st.agenda(st.day);
    // The titles stay in line, also behind a long time.
    let time = list.iter().map(|p| ui.p.measure(&when(st, p), 12.5, 600).ceil() + 10.0).fold(62.0, f32::max);
    for (i, p) in list.iter().enumerate() {
        let mut r = day_row(w, i).inset(0.0, 2.0);
        ui.plate(r, 11.0, c.card);
        let past = st.day < st.today() || !p.all_day && p.end.max(p.start) < st.now;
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
        if let Some(link) = p.link.as_ref().filter(|_| !past) {
            let w = ui.p.measure(tr("Join"), 12.5, 600) + 22.0;
            ui.button(r.cut_right(w + 5.0).center(w, 26.0), None, tr("Join"), Kind::Normal, Act::Join(link.clone())).detail = p.title.clone();
            r.cut_right(6.0);
        }
        let r = rect(r.x, r.y, r.w - 8.0, r.h);
        let w = ui.p.measure(&p.title, 13.0, 400).min(r.w);
        ui.text(&p.title, r, 13.0, 400, if past { c.dim } else { c.text });
        if !p.place.is_empty() && r.w - w > 60.0 {
            ui.text(&p.place, rect(r.x + w + 10.0, r.y, r.w - w - 10.0, r.h), 12.0, 400, c.faint);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::tests::{screen, state as plain, Easel};
    use mantel_protocol::json;
    use smooth_core::config::{Config, Edge};
    use smooth_core::date::Date;
    use smooth_core::ext::News;
    use smooth_core::store::OwnEvent;
    use smooth_platform::notify::Note;

    fn notes(st: &mut State, n: u32) {
        st.notes = (1..=n)
            .map(|id| Note { id, app: "Mail".into(), aumid: String::new(), title: "Hi".into(), body: String::new(), at: 0, face: None, click: None, source: None, tray: None, asks: false })
            .collect();
        st.gather();
    }

    #[test]
    fn a_thin_slider_of_the_player_is_not_taken_for_a_thick_one() {
        let easel = Easel::new();
        let mut st = plain();
        let now = std::time::Instant::now();
        st.track = Some(smooth_platform::media::Track {
            app: "player.exe".into(),
            title: "Song".into(),
            artist: String::new(),
            cover: None,
            playing: false,
            position: 30.0,
            duration: 200.0,
            at: now,
            can_next: true,
            can_prev: true,
            can_seek: true,
            source: None,
            sources: 1,
        });
        st.sound.sessions = vec![smooth_platform::audio::Session { exe: "player.exe".into(), volume: 0.5, muted: false, playing: true }];
        let ctx = screen(1080.0);
        let out = easel.draw(&st, ctx, size(&st, ctx), draw);
        let sliders: Vec<_> = out.spots.iter().filter(|s| matches!(s.act, Act::Slide(Slide::Seek | Slide::App(_)))).collect();
        assert_eq!(sliders.len(), 2);
        // Above this height the pointer is read as on a slider with round ends, which these do not have.
        for s in sliders {
            assert!(s.r.h <= 26.0, "{}: {} high, {} wide", s.label, s.r.h, s.r.w);
        }
    }

    #[test]
    fn many_notifications_do_not_push_the_button_to_clear_them_out_of_sight() {
        let easel = Easel::new();
        let mut st = plain();
        st.tab = Tab::Notes;
        let clear = |out: &Out| out.spots.iter().find(|s| matches!(s.act, Act::NotesClear)).map(|s| s.r);
        let ctx = screen(1080.0);
        assert!(clear(&easel.draw(&st, ctx, size(&st, ctx), draw)).is_none(), "nothing to clear");
        notes(&mut st, 5);
        let out = easel.draw(&st, ctx, size(&st, ctx), draw);
        let (list, total) = out.body.unwrap();
        assert!(clear(&out).unwrap().y >= list.bottom());
        assert!(clear(&easel.draw(&st, ctx, (list.w, total), body)).is_none(), "one is enough");
    }
    #[test]
    fn older_ones_of_a_sender_wait_behind_the_newest() {
        let easel = Easel::new();
        let (ctx, mut st) = (screen(1080.0), plain());
        st.tab = Tab::Notes;
        notes(&mut st, 5);
        assert_eq!(st.note_rows().len(), 5, "one sender needs no group");
        let other = st.history[1].clone();
        st.notes.iter_mut().find(|n| Entry::Windows(n.id) == other).unwrap().app = "Clock".into();
        let order: Vec<Entry> = st.history.clone();
        let shown = |st: &State| -> Vec<Entry> {
            let out = easel.draw(st, ctx, (420.0, 400.0), body);
            out.spots.iter().filter_map(|s| if let Act::NoteDismiss(id) = s.act { Some(Entry::Windows(id)) } else { None }).collect()
        };
        let all = |st: &State| easel.draw(st, ctx, (420.0, 400.0), body).spots.into_iter().find_map(|s| if let Act::NotesDismiss(of) = s.act { Some(of) } else { None });
        assert_eq!(shown(&st), [order[1].clone()], "the others go together");
        let mail = [0, 2, 3, 4].map(|i| order[i].clone());
        assert_eq!(all(&st).as_deref(), Some(&mail[..]), "what cannot be seen goes as well");
        st.unfolded = st.note_rows()[0].group.clone();
        let mut apart = mail.to_vec();
        apart.push(order[1].clone());
        assert_eq!((shown(&st), all(&st)), (apart, None));
    }
    #[test]
    fn a_typed_time_has_one_button_to_start_it() {
        let easel = Easel::new();
        let (ctx, mut st) = (screen(1080.0), plain());
        st.drafts.insert(Field::Timer, smooth_core::edit::TextBox::new("1h 30"));
        let out = easel.draw(&st, ctx, size(&st, ctx), draw);
        let buttons: Vec<_> = out.spots.iter().filter(|s| s.label == tr("Set a timer") && s.role != Role::Field).map(|s| &s.act).collect();
        assert!(matches!(buttons[..], [Act::Submit(Field::Timer)]), "{} buttons", buttons.len());
    }
    #[test]
    fn the_list_grows_with_what_waits_in_it() {
        let mut st = plain();
        st.cfg.home.month = false;
        let list = |st: &State, h: f32| shape(st, screen(h)).list;
        let few = size(&st, screen(1440.0)).1;
        assert_eq!(list(&st, 1440.0), LIST);
        notes(&mut st, 5);
        let five = 5.0 * NOTE + CLEAR;
        assert_eq!((list(&st, 1440.0), size(&st, screen(1440.0)).1), (five, few + five - LIST));
        st.tab = Tab::Notes;
        assert_eq!(list(&st, 1440.0), five, "the tabs stay where they are, whichever is chosen");
        notes(&mut st, 40);
        assert_eq!(list(&st, 1440.0), LIST_MOST);
        assert_eq!(list(&st, 680.0), LIST, "a low screen keeps it as it was");
    }
    #[test]
    fn the_month_of_the_clock_keeps_its_height() {
        let easel = Easel::new();
        let mut st = plain();
        for h in [1080.0, 617.0, 540.0] {
            let ctx = screen(h);
            // Four, five and six weeks.
            let tall: Vec<f32> = [(2027, 2), (2026, 9), (2026, 8)]
                .map(|(y, m)| {
                    st.day = Date::new(y, m, 1);
                    month_size(&st, ctx).1
                })
                .into();
            assert!(tall.iter().all(|t| *t == tall[0] && *t <= crate::layout::room(&st, ctx)), "{tall:?} on {h}");
            let out = easel.draw(&st, ctx, month_size(&st, ctx), month);
            assert_eq!(out.spots.iter().filter(|s| matches!(s.role, Role::Radio(_))).count(), 42);
            assert!(out.spots.iter().any(|s| matches!(s.act, Act::Field(Field::Agenda)) && s.r.bottom() <= tall[0]));
        }
        // The list of the day is the only part of it that scrolls.
        st.own = vec![OwnEvent { title: "Lunch".into(), start: st.day.at(720), all_day: None }];
        let ctx = screen(1080.0);
        let out = easel.draw(&st, ctx, month_size(&st, ctx), month);
        assert!(out.body.is_none() && out.panes.len() == 1);
        let rows = easel.draw(&st, ctx, (300.0, LINE), |ui| super::super::body(ui, &What::Calendar)).spots;
        assert!(rows.iter().any(|s| matches!(s.act, Act::EventDelete(0))));
    }
    #[test]
    fn a_new_event_can_be_typed_on_a_low_screen() {
        let easel = Easel::new();
        let mut st = state(0);
        // Six weeks, and more on that day than is ever shown.
        st.day = Date::new(2026, 8, 14);
        st.own = (8..14).map(|h| OwnEvent { title: "Lunch".into(), start: st.day.at(h * 60), all_day: None }).collect();
        // 1080 lines at 100, 125, 150, 175 and 200 %, and a small laptop.
        for h in [1080.0, 864.0, 768.0, 720.0, 617.0, 540.0] {
            for (month, floating, edge) in [false, true].into_iter().flat_map(|m| [(m, false, Edge::Bottom), (m, true, Edge::Bottom), (m, false, Edge::Left)]) {
                (st.cfg.home.month, st.cfg.bar.floating_panels, st.cfg.bar.edge) = (month, floating, edge);
                let ctx = screen(h);
                let (w, tall) = size(&st, ctx);
                let field = easel.draw(&st, ctx, (w, tall), draw).spots.into_iter().find(|s| matches!(s.act, Act::Field(Field::Agenda))).unwrap().r;
                let room = crate::layout::room(&st, ctx);
                assert!(field.h >= 36.0 && field.bottom() <= tall && field.bottom() <= room, "{field:?} in {tall} of {room} on {h}, month: {month}");
            }
        }
    }

    fn state(events: usize) -> State {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Config::default(), look);
        // Six weeks, from Monday on.
        st.cfg.general.week = smooth_core::config::Week::Monday;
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
            source: Some(0),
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
                let above = if s.wide { 0.0 } else { music + TIMER + TABS + s.list + UNDER };
                assert!(sh + 0.1 >= HEAD + above + full, "{w} {h}, {events} events: something is cut off");
            }
        }
        // A week is as low as it was before, and without the calendar nothing is beside anything.
        let mut st = state(0);
        st.cfg.home.month = false;
        assert_eq!(size(&st, on(1920.0, 1080.0)), (W, HEAD + MEDIA + TIMER + TABS + LIST + UNDER + calendar_height(1, 1)));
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
        let st = state(9);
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
        // They are in a list of their own, which scrolls.
        let ctx = on(1366.0, 768.0);
        let o = out(&st);
        let pane = o.panes.last().unwrap();
        assert_eq!((pane.id.as_str(), pane.area.h, pane.total), ("day", LINES as f32 * LINE, 9.0 * LINE));
        let mut list = Out::default();
        gfx.offscreen(pane.area.w as u32, pane.total as u32, 1.0, |p| {
            let mut ui = Ui::new(p, &st, ctx);
            ui.pane = o.scrolled().len() - 1;
            super::super::body(&mut ui, &What::Home);
            list = ui.out;
        })
        .unwrap();
        let asks = |c: &str| list.spots.iter().filter_map(|s| if let Act::Ask(a) = &s.act { (a.command == c).then(|| a.label.clone()) } else { None }).collect::<Vec<_>>();
        let titles: Vec<_> = (0..9).map(|i| format!("Event {i}")).collect();
        assert_eq!(asks("open"), titles);
        assert_eq!(asks("delete"), titles.iter().map(|t| format!("Delete: {t}")).collect::<Vec<_>>());
        assert!(list.spots.iter().enumerate().all(|(i, s)| i % 2 == 1 || day_row(pane.area.w, i / 2).contains(s.r.cx(), s.r.cy())));

        // Dots can be heard, too, and every day of the six weeks is there.
        let o = out(&st);
        let days: Vec<_> = o.spots.iter().filter(|s| matches!(s.role, Role::Radio(_)) && matches!(s.act, Act::Day(_))).collect();
        assert_eq!((days.len(), days.iter().filter(|d| !d.detail.is_empty()).count()), (42, 1));
        assert!(o.spots.iter().all(|s| !s.label.is_empty()));
    }
}
