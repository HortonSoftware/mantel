//! How a window looks. Everything is painted from what [`Page`] knows, and nothing is decided here.
use crate::page::{doing_share, doing_words, small, Do, Menu, Of, Page, Room, Verb, NAME, PATH, QUICK, SEARCH};
use crate::path::{crumbs, ending, same_path, START};
use crate::seen::*;
use crate::words::{fit, items, key, kind, number, plain, size, sort, two, when, Sort, Today};
use mantel_kit::compose::{Align, Bitmap, TextStyle};
use mantel_kit::shapes::color::Color;
use mantel_kit::shapes::{rect, Rect};
use mantel_kit::*;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

/// Signs of the icon font that have no name yet. Both fonts of Windows have them.
const ROWS: char = '\u{e8fd}';
const TILES: char = '\u{eca5}';
const MUSIC: char = '\u{e8d6}';
const CLOUD: char = '\u{e753}';
const DRIVE: char = '\u{eda2}';
const STICK: char = '\u{e88e}';
const NET: char = '\u{e839}';

/// Icons and thumbnails on their way to the screen. Many rows share one picture.
pub struct Faces {
    from: Arc<dyn Pictures>,
    all: HashMap<usize, (Arc<Pixels>, Rc<Bitmap>, u64)>,
    turn: u64,
    pub(crate) wanted: Vec<Want>,
}
impl Faces {
    pub fn new(from: Arc<dyn Pictures>) -> Faces {
        Faces { from, all: HashMap::new(), turn: 0, wanted: vec![] }
    }
    /// A new painting. What the last one had no use for goes.
    pub fn begin(&mut self) {
        let turn = self.turn;
        self.all.retain(|_, e| e.2 == turn);
        self.turn += 1;
    }
    /// And whether it is what is in the file.
    fn get(&mut self, w: &Want) -> Option<(Rc<Bitmap>, bool)> {
        let p = self.from.get(w)?;
        let turn = self.turn;
        // As long as we hold it, nothing else can be at its place.
        let e = self.all.entry(Arc::as_ptr(&p) as usize).or_insert_with(|| {
            let fits = p.bytes.len() == p.width as usize * p.height as usize * 4 && p.width > 0 && p.height > 0;
            let b = if fits { Bitmap::new(p.width, p.height, p.bytes.clone()) } else { Bitmap::new(1, 1, vec![0; 4]) };
            (p.clone(), b, turn)
        });
        e.2 = turn;
        Some((e.1.clone(), p.thumb))
    }
    fn want(&mut self, all: Vec<Want>) {
        if all != self.wanted {
            self.from.want(all.clone());
            self.wanted = all;
        }
    }
}

fn sign(s: Sign) -> char {
    let named = protocol_sign;
    match s {
        Sign::Home => named("home"),
        Sign::Desktop => named("screen"),
        Sign::Documents => named("file"),
        Sign::Downloads => named("download"),
        Sign::Pictures => named("picture"),
        Sign::Music => MUSIC,
        Sign::Videos => named("video"),
        Sign::Cloud => CLOUD,
        Sign::Drive => DRIVE,
        Sign::Removable => STICK,
        Sign::Network => NET,
    }
}
fn protocol_sign(name: &str) -> char {
    mantel_protocol::glyph::find(name).unwrap_or(' ')
}
fn is_drive(s: &Shortcut) -> bool {
    matches!(s.sign, Sign::Drive | Sign::Removable | Sign::Network)
}
/// Folders come first, and otherwise the order is not touched. With how many of those there are.
fn in_parts(known: &[Shortcut]) -> (Vec<&Shortcut>, usize) {
    let (drives, mut all): (Vec<_>, Vec<_>) = known.iter().partition(|s| is_drive(s));
    let folders = all.len();
    all.extend(drives);
    (all, folders)
}
fn part_name(part: usize, folders: usize) -> &'static str {
    if part == 0 && folders > 0 {
        "Folders"
    } else {
        "Drives"
    }
}
fn room_words(s: &Shortcut) -> String {
    s.room.map_or_else(String::new, |(free, all)| format!("{} free of {}", size(free), size(all)))
}
/// Of the text on something chosen, which in a contrast theme lies on the highlight.
fn ink(t: &Tokens, on: bool, i: Ink) -> Color {
    t.ink(if on && t.contrast.is_some() { Ink::OnAccent } else { i })
}
fn chosen(ui: &mut Ui<Do>, r: Rect, corner: Corner) {
    let t = *ui.t;
    let c = t.fill(Fill::Accent);
    let c = if t.contrast.is_some() { c } else { c.alpha(if t.palette.dark { 0.30 } else { 0.20 }) };
    ui.paint(|p| p.fill(r, t.corner(corner), c));
}
/// Files that are held over this would go there.
fn target(ui: &mut Ui<Do>, r: Rect, corner: Corner) {
    let (t, c) = (*ui.t, ui.t.fill(Fill::Accent));
    ui.paint(|p| {
        if t.contrast.is_none() {
            p.fill(r, t.corner(corner), c.alpha(0.14));
        }
        p.stroke(r, t.corner(corner), 1.5, c);
    });
}
/// A button with a sign that has no name yet.
fn sign_button(ui: &mut Ui<Do>, id: &str, r: Rect, c: char, name: &str, disabled: bool, action: Do) {
    let (size, col) = (ui.t.glyph(), ui.ink(if disabled { Ink::Disabled } else { Ink::Text }));
    ui.paint(|p| p.icon(c, r, size, col));
    ui.icon_button(id, r, Glyph::BLANK, name, disabled, action);
}
fn level(ui: &mut Ui<Do>, r: Rect, (free, all): (u64, u64)) {
    let t = *ui.t;
    let used = if all == 0 { 0.0 } else { 1.0 - (free as f64 / all as f64).clamp(0.0, 1.0) as f32 };
    // Little is left when hardly anything large fits any more.
    let full = used > 0.9;
    ui.surface(r, Corner::Full, Fill::Track);
    let col = if full { t.ink(Ink::Bad) } else { t.fill(Fill::Accent) };
    ui.paint(|p| p.fill(rect(r.x, r.y, (r.w * used).max(r.h), r.h), r.h / 2.0, col));
}

/// From where to where each column of the list reaches. One for which there is no room is not there.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Columns {
    name: (f32, f32),
    changed: Option<(f32, f32)>,
    kind: Option<(f32, f32)>,
    size: Option<(f32, f32)>,
}
impl Columns {
    fn of(w: f32, icon: f32, k: f32) -> Columns {
        let k = k.min(1.75);
        let (pad, gap) = (12.0, 16.0);
        let mut right = w - pad;
        let mut cut = |width: f32, least: f32| {
            (w >= least * k).then(|| {
                let at = right - width * k;
                right = at - gap;
                (at, width * k)
            })
        };
        let size = cut(66.0, 330.0);
        let kind = cut(112.0, 600.0);
        let changed = cut(164.0, 440.0);
        let x = 10.0 + icon + 10.0;
        Columns { name: (x, (right - x).max(20.0)), changed, kind, size }
    }
}

impl Page {
    pub(crate) fn draw(&mut self, ui: &mut Ui<Do>, area: Rect) {
        let t = *ui.t;
        let (edge, gap, tight) = (t.space(Space::Edge), t.space(Space::Gap), t.space(Space::Tight));
        let mut a = rect(area.x, area.y + 2.0, area.w, area.h - 2.0);
        let mut bar = a.cut_top(t.height(Height::Field)).inset(gap, 0.0);
        a.cut_top(tight);
        // The places need room that a narrow window has not. The way there is still in the path.
        let side = if area.w >= 660.0 * t.text_scale.min(1.4) { 196.0 * t.text_scale.min(1.4) } else { 0.0 };
        let known = self.known();

        let tool = t.height(Height::Control);
        let mut lead = bar.cut_left(if side > 0.0 { side } else { 3.0 * tool + tight });
        let (back, forward) = (self.back.is_empty(), self.forward.is_empty());
        for (id, g, name, off, act) in
            [("back", "chevron-left", "Back", back, Do::Back), ("forward", "chevron-right", "Forward", forward, Do::Forward), ("up", "chevron-up", "Up", self.at == Place::Start, Do::Up)]
        {
            let r = lead.cut_left(tool + 2.0);
            ui.icon_button(id, r.center(tool, tool), g, name, off, act);
        }
        // Where nothing is open there is nothing to look through.
        let open = self.at != Place::Start;
        if open {
            let r = bar.cut_right(tool);
            let (c, name) = if self.kept.grid { (ROWS, "Show as a list") } else { (TILES, "Show as a grid") };
            sign_button(ui, "view", r.center(tool, tool), c, name, false, Do::View);
            bar.cut_right(tight);
            let field = bar.cut_right((bar.w * 0.34).min(240.0));
            bar.cut_right(tight);
            self.search_field(ui, field);
        }
        self.path_bar(ui, bar, &known);

        if side > 0.0 {
            let s = a.cut_left(gap + side - tight);
            let s = rect(s.x + gap - 4.0, s.y, s.w - gap - 8.0, s.h - tight);
            self.places(ui, s, &known);
        }
        let mut main = rect(a.x + gap, a.y, a.w - 2.0 * gap, a.h);
        if side > 0.0 {
            main = rect(a.x + tight, a.y, a.w - tight - gap, a.h);
        }
        if let Some(why) = &self.trouble {
            ui.note(&mut main, Tone::Warning, why);
            main.cut_top(tight);
        }
        if self.shown.place == Place::Start {
            // Something from another folder may still be under way.
            if !self.deeds.doing.is_empty() || self.deeds.notice.is_some() {
                let foot = main.cut_bottom(self.foot(&t));
                self.under_way(ui, foot);
            }
            self.failures(ui, &mut main);
            self.start(ui, main, &known);
        } else {
            self.folder(ui, main, edge);
        }
        if let Some(d) = self.waiting {
            ui.wake(ui.now + d.as_millis() as u64 + 1);
        }
        if self.deeds.rolls() {
            ui.wake(ui.now + 1);
        }
        if self.deeds.expects() {
            ui.wake(ui.now + 300);
        }
        self.popups(ui, area);
    }
    fn foot(&self, t: &Tokens) -> f32 {
        t.height(Height::Small) + 8.0
    }
    /// What went wrong stays until somebody has read it. Cut off the bottom of `a`.
    fn failures(&self, ui: &mut Ui<Do>, a: &mut Rect) {
        let t = *ui.t;
        let wrong = self.deeds.naming.as_ref().and_then(|n| n.wrong.as_deref());
        let (words, tone) = match (wrong, self.deeds.failed.first()) {
            (Some(w), _) => (w, Tone::Warning),
            (None, Some(w)) => (w.as_str(), Tone::Bad),
            _ => return,
        };
        let button = if wrong.is_some() { 0.0 } else { t.height(Height::Small) };
        let h = ui.note_height(words, a.w, button);
        let mut r = a.cut_bottom(h);
        a.cut_bottom(t.space(Space::Tight));
        let end = ui.note_with("failed", &mut r, tone, words, button);
        if wrong.is_none() {
            ui.icon_button("read", end.center(button, button), "close", "Dismiss", false, Do::Read);
        }
    }
    /// At the right of the last line: how far it is, or what was just done. Says how much of the line that takes.
    fn under_way(&self, ui: &mut Ui<Do>, r: Rect) -> f32 {
        let t = *ui.t;
        let h = t.height(Height::Small);
        let mut a = rect(r.x, r.y + (r.h - h) / 2.0, r.w, h);
        let all = &self.deeds.doing;
        if let Some(oldest) = all.iter().map(|d| d.since.elapsed()).max() {
            // Most of it is over before anybody would look.
            if let Some(d) = QUICK.checked_sub(oldest).filter(|d| !d.is_zero()) {
                ui.wake(ui.now + d.as_millis() as u64 + 1);
                return 0.0;
            }
            let words = doing_words(all);
            ui.icon_button("stop", a.cut_right(h), "close", "Stop", false, Do::Stop);
            a.cut_right(4.0);
            let level = doing_share(all).map_or(Level::Busy, Level::Share);
            ui.progress("progress", a.cut_right((r.w * 0.22).clamp(48.0, 120.0)), &words, level);
            a.cut_right(t.space(Space::Gap));
            let words = fit(&words, a.w, &|s| ui.width(s, Type::Caption));
            let w = ui.width(&words, Type::Caption) + 1.0;
            ui.text(rect(a.right() - w, a.y, w, h), &words, Type::Caption, Ink::Dim);
            return r.right() - a.right() + w;
        }
        let Some(n) = &self.deeds.notice else { return 0.0 };
        if let Some(d) = n.left() {
            ui.wake(ui.now + d.as_millis() as u64 + 1);
        }
        if self.undoable() {
            let b = Button::new("Undo");
            ui.button("undo", a.cut_right(ui.button_width(&b)), b, Do::Undo);
            a.cut_right(t.space(Space::Gap));
        }
        let words = fit(&n.words, a.w, &|s| ui.width(s, Type::Caption));
        let w = ui.width(&words, Type::Caption) + 1.0;
        let at = rect(a.right() - w, a.y, w, h);
        ui.news("notice", at, &words, Type::Caption, Ink::Text);
        r.right() - at.x
    }

    fn path_bar(&mut self, ui: &mut Ui<Do>, r: Rect, known: &[Shortcut]) {
        let t = *ui.t;
        let full = match &self.at {
            Place::Folder(p) => plain(p.as_os_str()),
            Place::Start => START.into(),
        };
        if let Some(l) = &self.path {
            let text = l.text();
            ui.field(PATH, r, Field { label: "Path", text: &text, caret: l.caret(), select: Some(l.marked()), ..Default::default() }, Do::Path);
            return;
        }
        // Beside its parts the path is a field to write in.
        ui.field(PATH, r, Field { label: "Path", hint: " ", ..Default::default() }, Do::Path);
        ui.say(PATH, &full);
        let all = match &self.at {
            Place::Folder(p) => crumbs(p, known),
            Place::Start => vec![],
        };
        let h = r.h - 10.0;
        let (pad, apart) = (8.0, 14.0);
        let mut a = r.inset(5.0, 5.0);
        // Something to click beside them always stays.
        let start = all.is_empty();
        // In a narrow window the name of the folder needs all the room there is.
        let narrow = !start && r.w < 270.0 * t.text_scale.min(1.5);
        a.cut_right(if narrow { 10.0 } else { 24.0 });
        let home = a.cut_left(if narrow { 0.0 } else { h + 4.0 });
        let glyph = protocol_sign("screen");
        let (size, col) = (t.glyph(), t.ink(if start { Ink::Text } else { Ink::Dim }));
        if !narrow {
            ui.paint(|p| p.icon(glyph, home, size, col));
            ui.icon_button("crumb-start", home, Glyph::BLANK, START, false, Do::Crumb(0));
        }
        if start {
            let w = ui.width(START, Type::Strong).min(a.w);
            ui.paint(|p| p.text(START, rect(a.x + 4.0, r.y, w + 1.0, r.h), t.style(Type::Strong, Ink::Text)));
            return;
        }
        let last = all.len() - 1;
        let style = |i: usize| if i == last { (Type::Strong, Ink::Text) } else { (Type::Body, Ink::Dim) };
        let widths: Vec<f32> = all.iter().enumerate().map(|(i, c)| ui.width(&c.0, style(i).0) + 2.0 * pad + 1.0).collect();
        // From the end on, as many as there is room for. The others are in a menu.
        let mut from = last;
        let mut used = widths[last] + apart;
        while from > 0 && used + widths[from - 1] + apart + if from > 1 { h + apart } else { 0.0 } <= a.w {
            from -= 1;
            used += widths[from] + apart;
        }
        let arrow = |ui: &mut Ui<Do>, a: &mut Rect| {
            let r = a.cut_left(apart);
            let (c, col) = (protocol_sign("chevron-right"), t.ink(Ink::Faint));
            ui.paint(|p| p.icon(c, r, 8.0 * t.text_scale.min(1.5), col));
        };
        self.hidden_crumbs = all[..from].to_vec();
        if from > 0 {
            if !narrow {
                arrow(ui, &mut a);
            }
            let m = a.cut_left(h);
            self.crumbs_at = (m.x, r.bottom() + 4.0);
            ui.icon_button("crumbs", m, "more", "More of the path", false, Do::Crumbs);
        }
        for (i, (name, _)) in all.iter().enumerate().skip(from) {
            if !narrow || from > 0 {
                arrow(ui, &mut a);
            }
            let (ty, i_) = style(i);
            let b = a.cut_left(widths[i].min(a.w));
            let inner = b.inset(pad, 0.0);
            let words = fit(name, inner.w + 0.5, &|s| ui.width(s, ty));
            ui.paint(|p| p.text(&words, rect(inner.x, r.y, inner.w + 1.0, r.h), t.style(ty, i_)));
            if self.deeds.marked(Do::Crumb(i + 1)) {
                target(ui, b, Corner::Inner);
            }
            ui.icon_button(Id::from("crumb").with(i as u64), b, Glyph::BLANK, name, false, Do::Crumb(i + 1));
        }
    }
    fn search_field(&mut self, ui: &mut Ui<Do>, r: Rect) {
        let text = self.search.text();
        let l = &self.search;
        ui.field(SEARCH, r, Field { label: "Search", glyph: Some("search".into()), text: &text, caret: l.caret(), select: Some(l.marked()), ..Default::default() }, Do::Search);
        if !text.is_empty() {
            let h = r.h;
            ui.icon_button("clear", rect(r.right() - h, r.y, h, h).center(h - 10.0, h - 10.0), "close", "Clear the search", false, Do::ClearSearch);
        }
    }

    fn places(&self, ui: &mut Ui<Do>, view: Rect, known: &[Shortcut]) {
        let t = *ui.t;
        let (order, folders) = in_parts(known);
        let row = t.line(Type::Body) + 16.0;
        let cells = Rc::new(Cells::new(view.w, view.w, 0.0, row, 1.0, t.line(Type::Label) + 14.0, &[folders, order.len() - folders]));
        let head = |ui: &mut Ui<Do>, i: usize, r: Rect| {
            ui.text(rect(r.x + 10.0, r.y + 6.0, r.w - 10.0, r.h - 10.0), part_name(i, folders), Type::Label, Ink::Dim);
        };
        ui.grid("places", view, "Places", &cells, &|i| key(order[i].path.as_os_str()), Do::Beside, head, |ui, i, id, r| {
            let s = order[i];
            let on = matches!(&self.at, Place::Folder(p) if same_path(p, &s.path));
            if on {
                chosen(ui, r, Corner::Inner);
            }
            if self.deeds.marked(Do::Place(key(s.path.as_os_str()))) {
                target(ui, r, Corner::Inner);
            }
            let size = t.glyph();
            let (c, col) = (sign(s.sign), ink(&t, on, if on { Ink::Text } else { Ink::Dim }));
            let x = r.x + 10.0 + size + 11.0;
            let w = r.right() - x - 10.0;
            let words = fit(&s.name, w, &|n| ui.width(n, Type::Body));
            let up = if s.room.is_some() { 3.0 } else { 0.0 };
            let style = TextStyle { color: ink(&t, on, Ink::Text), ..t.style(Type::Body, Ink::Text) };
            ui.paint(|p| {
                p.icon(c, rect(r.x + 10.0, r.y, size, r.h), size, col);
                p.text(&words, rect(x, r.y - up, w + 1.0, r.h), style);
            });
            if let Some(room) = s.room {
                level(ui, rect(x, r.bottom() - 8.0, w, 3.0), room);
            }
            ui.cell(id, r, t.corner(Corner::Inner), &s.name, &room_words(s), on, Do::Place(key(s.path.as_os_str())));
        });
    }

    /// Where nothing is open: the same places, large.
    fn start(&self, ui: &mut Ui<Do>, main: Rect, known: &[Shortcut]) {
        let t = *ui.t;
        let (order, folders) = in_parts(known);
        let view = rect(main.x, main.y, main.w - 8.0, main.h - 8.0);
        let k = t.text_scale.min(1.75);
        let h = t.line(Type::Strong) + t.line(Type::Caption) + 34.0;
        let cells = Rc::new(Cells::new(view.w, 214.0 * k, 0.0, h, 10.0, t.line(Type::Label) + 16.0, &[folders, order.len() - folders]));
        let head = |ui: &mut Ui<Do>, i: usize, r: Rect| {
            ui.text(rect(r.x + 2.0, r.y + 6.0, r.w, r.h - 12.0), part_name(i, folders), Type::Label, Ink::Dim);
        };
        ui.grid("start", view, "Folders and drives", &cells, &|i| key(order[i].path.as_os_str()), Do::Beside, head, |ui, i, id, r| {
            let s = order[i];
            ui.surface(r, Corner::Card, Fill::Card);
            if self.deeds.marked(Do::Place(key(s.path.as_os_str()))) {
                target(ui, r, Corner::Card);
            }
            let d = 38.0 * t.text_scale.min(1.4);
            let tile = rect(r.x + 14.0, r.cy() - d / 2.0, d, d);
            ui.surface(tile, Corner::Inner, Fill::Track);
            let (c, col) = (sign(s.sign), t.ink(Ink::Accent));
            ui.paint(|p| p.icon(c, tile, d * 0.47, col));
            let x = tile.right() + 14.0;
            let w = r.right() - 16.0 - x;
            let (one, two) = (t.line(Type::Strong), t.line(Type::Caption));
            let words = fit(&s.name, w, &|n| ui.width(n, Type::Strong));
            let below = room_words(s);
            let all = one + s.room.map_or(0.0, |_| two + 9.0);
            let y = r.cy() - all / 2.0;
            ui.paint(|p| {
                p.text(&words, rect(x, y, w + 1.0, one), t.style(Type::Strong, Ink::Text));
                p.text(&below, rect(x, y + one + 9.0, w + 1.0, two), t.style(Type::Caption, Ink::Dim));
            });
            if let Some(room) = s.room {
                level(ui, rect(x, y + one + 4.0, w, 4.0), room);
            }
            ui.cell(id, r, t.corner(Corner::Card), &s.name, &below, false, Do::Place(key(s.path.as_os_str())));
        });
    }

    fn folder(&mut self, ui: &mut Ui<Do>, main: Rect, edge: f32) {
        let t = *ui.t;
        let mut a = main;
        let foot = a.cut_bottom(self.foot(&t));
        self.failures(ui, &mut a);
        let icon = 20.0 * t.text_scale.min(1.6);
        // Room for the scroll bar.
        let w = a.w - 8.0;
        let columns = Columns::of(w, icon, t.text_scale);
        let count = self.shown.count();
        let failed = matches!(self.shown.how, How::Failed(_));
        if count > 0 || self.shown.filtered() {
            let head = a.cut_top(t.line(Type::Label) + 14.0);
            self.headings(ui, rect(head.x, head.y, w, head.h), &columns);
        }
        if let (How::Failed(why), true) = (&self.shown.how, count > 0) {
            ui.note(&mut a, Tone::Warning, &why_words(why));
            a.cut_top(t.space(Space::Tight));
        }
        let view = rect(a.x, a.y, w, a.h);
        (self.area, self.height) = (view, view.h);
        let room = Room { w: view.w, tokens: t, grid: self.kept.grid, count };
        if self.cells.as_ref().is_none_or(|c| c.0 != room) {
            if self.cells.as_ref().is_none_or(|c| (c.0.w, c.0.tokens.text_scale, c.0.grid) != (room.w, t.text_scale, room.grid)) {
                self.cut.clear();
            }
            self.lay(room);
        }
        self.footer(ui, foot);
        if count == 0 {
            // Nothing in it, but a right click there is one on the folder.
            let cells = Rc::new(Cells::new(view.w, view.w, 0.0, 1.0, 0.0, 0.0, &[]));
            ui.grid(self.list(), view, &self.list_name(), &cells, &|i| i as u64, Do::List, |_, _, _| {}, |_, _, _, _| {});
            ui.eager(self.list());
            if self.deeds.marked(Do::List) {
                target(ui, view.inset(-2.0, 0.0), Corner::Control);
            }
            if failed || self.shown.how == How::Ready || self.shown.filtered() {
                self.nothing(ui, view, edge);
            } else if self.waiting.is_none() {
                self.busy(ui, view);
            }
            self.faces.want(vec![]);
            return;
        }
        if self.kept.grid {
            self.tiles(ui, view);
        } else {
            self.rows(ui, view, &columns, icon);
        }
        ui.eager(self.list());
        if self.deeds.marked(Do::List) {
            target(ui, view.inset(-2.0, 0.0), Corner::Control);
        }
    }
    /// A screen reader says it when one comes into the list.
    fn list_name(&self) -> String {
        let base = self.shown.folder().unwrap_or(Path::new(""));
        format!("{}, {}", plain(base.file_name().unwrap_or(base.as_os_str())), items(self.shown.count()))
    }
    fn headings(&self, ui: &mut Ui<Do>, r: Rect, c: &Columns) {
        let t = *ui.t;
        let o = self.kept.order;
        // Over the grid they are only for the order, one beside the other.
        let mut x = r.x;
        for (by, name, at) in [(By::Name, "Name", Some(c.name)), (By::Changed, "Changed", c.changed), (By::Kind, "Kind", c.kind), (By::Size, "Size", c.size)] {
            let on = o.by == by;
            let (ty, i) = (Type::Label, if on { Ink::Text } else { Ink::Dim });
            let (w, arrow) = (ui.width(name, ty), 9.0 * t.text_scale.min(1.5));
            let all = w + if on { arrow + 6.0 } else { 0.0 };
            let (at, right) = if self.kept.grid {
                let at = x;
                x += w + arrow + 26.0;
                (at + 10.0, false)
            } else {
                let Some((from, wide)) = at else { continue };
                // Numbers stand at the right of their column, and so does what they are called.
                if by == By::Size {
                    (r.x + from + wide - w, true)
                } else {
                    (r.x + from, false)
                }
            };
            let sign = protocol_sign(if o.down { "chevron-down" } else { "chevron-up" });
            let (style, faint) = (t.style(ty, i), t.ink(Ink::Dim));
            ui.paint(|p| {
                p.text(name, rect(at, r.y, w + 1.0, r.h), style);
                if on {
                    let x = if right { at - arrow - 6.0 } else { at + w + 6.0 };
                    p.icon(sign, rect(x, r.y, arrow, r.h), arrow, faint);
                }
            });
            let from = if right { at + w - all } else { at };
            let said = format!(
                "Sort by {}{}",
                name.to_lowercase(),
                if !on {
                    ""
                } else if o.down {
                    ", descending"
                } else {
                    ", ascending"
                }
            );
            ui.icon_button(Id::from("sort").with(by as u64), rect(from - 8.0, r.y + 2.0, all + 16.0, r.h - 5.0), Glyph::BLANK, &said, false, Do::Sort(by));
        }
    }
    fn footer(&self, ui: &mut Ui<Do>, mut r: Rect) {
        // The row went, but what somebody has written has not.
        if let Some(n) = self.deeds.naming.as_ref().filter(|n| self.shown.row(n.key).is_none()) {
            name_field(ui, rect(r.x, r.y, r.w.min(320.0), r.h - 2.0), &n.line);
            return;
        }
        let taken = self.under_way(ui, r);
        if taken > 0.0 {
            r.cut_right(taken + ui.t.space(Space::Gap));
        }
        let n = self.shown.count();
        let mut words = if self.shown.filtered() { format!("{} of {}", number(n), items(self.shown.items.len())) } else { items(n) };
        match self.shown.how {
            How::Reading => words = if self.shown.items.is_empty() { "Reading".into() } else { format!("{words} so far") },
            How::Failed(_) if self.shown.items.is_empty() => return,
            _ => {}
        }
        let p = self.picked;
        if p.count > 0 {
            words += &format!("   \u{b7}   {} chosen", number(p.count));
            // How large a folder is nobody has looked up.
            if p.folders < p.count {
                words += &format!(", {}", size(p.bytes));
            }
        }
        // In a narrow window what happens is worth more than how many there are.
        if taken == 0.0 || ui.width(&words, Type::Caption) <= r.w - 10.0 {
            ui.text(rect(r.x + 10.0, r.y, r.w - 10.0, r.h), &words, Type::Caption, Ink::Dim);
        }
    }
    fn nothing(&self, ui: &mut Ui<Do>, a: Rect, edge: f32) {
        let t = *ui.t;
        let (glyph, words, help) = match &self.shown.how {
            How::Failed(why) => {
                (if *why == Why::Denied { "lock" } else { "warning" }, why_words(why), Some(if *why == Why::Denied { ("Open in Explorer", Do::Explorer) } else { ("Try again", Do::Again) }))
            }
            _ if self.shown.filtered() => ("search", "Nothing found".into(), None),
            _ if self.shown.left > 0 => ("folder", format!("Only hidden: {}", items(self.shown.left)), Some(("Show hidden", Do::Hidden))),
            _ => ("folder", "This folder is empty".into(), None),
        };
        let (size, line, gap) = (32.0, t.line(Type::Body), t.space(Space::Gap));
        let h = ui.lines(&words, Type::Body, (a.w - 2.0 * edge).min(420.0)).max(line);
        let control = t.height(Height::Control);
        let all = size + gap + h + help.map_or(0.0, |_| gap + 4.0 + control);
        let mid = a.center((a.w - 2.0 * edge).min(420.0), all);
        let col = t.ink(Ink::Faint);
        ui.paint(|p| p.icon(protocol_sign(glyph), rect(mid.x, mid.y, mid.w, size), size, col));
        let style = TextStyle { align: Align::Center, wrap: true, ..t.style(Type::Body, Ink::Dim) };
        let at = rect(mid.x, mid.y + size + gap, mid.w, h + 1.0);
        ui.paint(|p| p.text(&words, at, style));
        ui.picture("nothing", at, &words);
        if let Some((name, act)) = help {
            let b = Button::new(name);
            let w = ui.button_width(&b);
            ui.button("help", rect(mid.cx() - w / 2.0, at.bottom() + gap + 3.0, w, control), b, act);
        }
    }
    fn busy(&self, ui: &mut Ui<Do>, a: Rect) {
        // Most folders are there before anybody would look at it.
        const PATIENCE: u64 = 500;
        let so_far = self.since().as_millis() as u64;
        if so_far < PATIENCE {
            return ui.wake(ui.now + PATIENCE - so_far + 1);
        }
        ui.ring("busy", a.center(34.0, 34.0), "Reading", Level::Busy, "");
    }

    fn rows(&mut self, ui: &mut Ui<Do>, view: Rect, c: &Columns, icon: f32) {
        let t = *ui.t;
        let (list, name) = (self.list(), self.list_name());
        let Page { shown, chosen: picked, faces, cells: Some((_, cells)), cut, clock, deeds, .. } = self else { return };
        let Some(base) = shown.folder() else { return };
        let today = Today::at(clock());
        ui.wake(ui.now + today.left);
        let px = (icon * ui.scale()).ceil() as u32;
        let radius = t.corner(Corner::Inner);
        let mut near = vec![];
        ui.grid(
            list,
            view,
            &name,
            cells,
            &|i| shown.key(i),
            Do::List,
            |_, _, _| {},
            |ui, i, id, r| {
                let (item, k) = (shown.item(i), shown.key(i));
                let on = picked.contains(&k);
                if on {
                    chosen(ui, r, Corner::Inner);
                }
                if deeds.marked(Do::Item(k)) {
                    target(ui, r, Corner::Inner);
                }
                let (pale, naming) = (deeds.pale(k), deeds.naming.as_ref().filter(|n| n.key == k));
                let w = want(base, item, px, false);
                face(ui, faces, &w, item, rect(r.x + 10.0, r.cy() - icon / 2.0, icon, icon), on, pale);
                near.push((r.cy(), w));
                // A cloud behind the name of what is not on this PC.
                let cloud = if item.away { t.glyph() + 8.0 } else { 0.0 };
                let words = &cut.entry(k).or_insert_with(|| (fit(&plain(&item.name), c.name.1 - cloud, &|n| ui.width(n, Type::Body)), String::new())).0;
                let main = TextStyle { color: ink(&t, on, if item.hidden { Ink::Dim } else { Ink::Text }), ..t.style(Type::Body, Ink::Text) };
                let dim = TextStyle { color: ink(&t, on, Ink::Dim), ..t.style(Type::Body, Ink::Dim) };
                let (main, dim) = (paler(&t, on, main, pale), paler(&t, on, dim, pale));
                let (when, kind) = (when(item.changed, &today), kind(item));
                let size = if item.folder { String::new() } else { size(item.size) };
                let named = ui.width(words, Type::Body);
                ui.paint(|p| {
                    if naming.is_none() {
                        p.text(words, rect(r.x + c.name.0, r.y, c.name.1 + 1.0, r.h), main);
                    }
                    if item.away && naming.is_none() {
                        p.icon(CLOUD, rect(r.x + c.name.0 + named + 8.0, r.y, t.glyph(), r.h), t.glyph() * 0.86, dim.color);
                    }
                    let put = |at: Option<(f32, f32)>, s: &str, align: Align| {
                        if let Some((x, w)) = at {
                            p.text(s, rect(r.x + x, r.y, w, r.h), TextStyle { align, ..dim });
                        }
                    };
                    put(c.changed, &when, Align::Left);
                    put(c.kind, &kind, Align::Left);
                    put(c.size, &size, Align::Right);
                });
                ui.cell(id, r, radius, &plain(&item.name), &more(item, &kind, &size, &when, deeds.cut.contains(&k)), on, Do::Item(k));
                // Beside the name is empty space, from which a frame is drawn. What is chosen can be taken anywhere.
                if !on {
                    ui.taken_by(id, rect(r.x, r.y, c.name.0 + named.max(24.0) + 10.0, r.h));
                }
                if let Some(n) = naming {
                    let pad = t.space(Space::Gap);
                    ui.inside(id, |ui| name_field(ui, rect(r.x + c.name.0 - pad, r.y + 1.0, c.name.1 + pad, r.h - 2.0), &n.line));
                }
            },
        );
        nearest(faces, near);
    }
    fn tiles(&mut self, ui: &mut Ui<Do>, view: Rect) {
        let t = *ui.t;
        let (list, name) = (self.list(), self.list_name());
        let Page { shown, chosen: picked, faces, cells: Some((_, cells)), cut, clock, deeds, .. } = self else { return };
        let Some(base) = shown.folder() else { return };
        let today = Today::at(clock());
        ui.wake(ui.now + today.left);
        let radius = t.corner(Corner::Inner);
        let (line, scale) = (t.line(Type::Caption), ui.scale());
        let mut near = vec![];
        ui.grid(
            list,
            view,
            &name,
            cells,
            &|i| shown.key(i),
            Do::List,
            |_, _, _| {},
            |ui, i, id, r| {
                let (item, k) = (shown.item(i), shown.key(i));
                let on = picked.contains(&k);
                if on {
                    chosen(ui, r, Corner::Inner);
                }
                if deeds.marked(Do::Item(k)) {
                    target(ui, r, Corner::Inner);
                }
                let (pale, naming) = (deeds.pale(k), deeds.naming.as_ref().filter(|n| n.key == k));
                let text = 2.0 * line;
                let place = rect(r.x + 10.0, r.y + 10.0, r.w - 20.0, r.h - text - 24.0);
                // Up to a whole number of eight, so that a window that is being resized does not read everything again at every step.
                let px = ((place.w * scale / 8.0).ceil() as u32 * 8).max(16);
                let w = want(base, item, px, true);
                face(ui, faces, &w, item, place, on, pale);
                near.push((r.cy(), w));
                let inner = rect(r.x + 7.0, place.bottom() + 7.0, r.w - 14.0, line);
                let (one, below) = cut.entry(k).or_insert_with(|| two(&plain(&item.name), inner.w, &|n| ui.width(n, Type::Caption)));
                let style = TextStyle { align: Align::Center, color: ink(&t, on, if item.hidden { Ink::Dim } else { Ink::Text }), ..t.style(Type::Caption, Ink::Text) };
                let style = paler(&t, on, style, pale);
                let cloud = ink(&t, on, Ink::Dim);
                ui.paint(|p| {
                    if naming.is_none() {
                        p.text(one, rect(inner.x - 1.0, inner.y, inner.w + 2.0, line), style);
                        p.text(below, rect(inner.x - 1.0, inner.y + line, inner.w + 2.0, line), style);
                    }
                    if item.away {
                        p.icon(CLOUD, rect(r.right() - 24.0, r.y + 6.0, 18.0, 18.0), 13.0, cloud);
                    }
                });
                let (kind, when) = (kind(item), when(item.changed, &today));
                let size = if item.folder { String::new() } else { size(item.size) };
                ui.cell(id, r, radius, &plain(&item.name), &more(item, &kind, &size, &when, deeds.cut.contains(&k)), on, Do::Item(k));
                if let Some(n) = naming {
                    ui.inside(id, |ui| name_field(ui, rect(r.x + 3.0, place.bottom() + 3.0, r.w - 6.0, r.bottom() - place.bottom() - 6.0), &n.line));
                }
            },
        );
        nearest(faces, near);
    }

    fn popups(&self, ui: &mut Ui<Do>, area: Rect) {
        let t = *ui.t;
        if let Some(m) = &self.menu {
            let undo = m.undo.as_ref().map_or_else(String::new, |u| format!("Undo {}", fit(&small(&u.1), 200.0 * t.text_scale, &|s| ui.width(s, Type::Body))));
            let lines: Vec<MenuLine> = match &m.of {
                Of::Crumbs(all) => all.iter().map(|(n, _)| MenuLine { label: n, glyph: Some("folder".into()), ..Default::default() }).collect(),
                _ => m.verbs.iter().map(|v| self.line(*v, m, &undo)).collect(),
            };
            let (w, h) = ui.menu_size(&lines);
            let w = w.min(area.w - 16.0);
            let r = rect(m.at.0.min(area.right() - w - 8.0).max(8.0), m.at.1.min(area.bottom() - h - 8.0).max(8.0), w, h);
            ui.popup("menu", r, Do::Dismiss, |ui| ui.menu("lines", r, "Actions", &lines, Do::Line));
        }
        if let Some((words, does, danger)) = self.question() {
            let edge = t.space(Space::Edge) + 4.0;
            let (yes, no) = (if danger { Button::danger(does) } else { Button::primary(does) }, Button::new("Cancel"));
            let w = (ui.width(&words, Type::Heading) + 2.0 * edge + 8.0).max(320.0).min(area.w - 32.0).min(560.0 * t.text_scale.min(1.4));
            // A long name takes a second line.
            let line = ui.lines(&words, Type::Heading, w - 2.0 * edge).max(t.height(Height::Small));
            let r = area.center(w, line + t.space(Space::Wide) + t.height(Height::Control) + 2.0 * edge);
            ui.popup("ask", r, Do::Dismiss, |ui| {
                let mut a = r.inset(edge, edge);
                let at = a.cut_top(line + 1.0);
                let style = TextStyle { wrap: true, ..t.style(Type::Heading, Ink::Text) };
                ui.paint(|p| p.text(&words, at, style));
                ui.picture("question", at, &words);
                let mut low = a.cut_bottom(t.height(Height::Control));
                let (y, n) = (ui.button_width(&yes), ui.button_width(&no));
                let yes_at = low.cut_right(y);
                low.cut_right(t.space(Space::Tight));
                ui.button("no", low.cut_right(n), no, Do::Dismiss);
                ui.button("yes", yes_at, yes, Do::Yes);
            });
        }
    }
    fn line<'a>(&self, v: Verb, m: &Menu, undo: &'a str) -> MenuLine<'a> {
        let inside = m.of != Of::Chosen;
        let (label, glyph, keys) = match v {
            Verb::Open => ("Open", "open", if inside { "" } else { "Enter" }),
            Verb::Window => ("Open in new window", "restore", if inside { "" } else { "Ctrl+Enter" }),
            Verb::Cut => ("Cut", "cut", "Ctrl+X"),
            Verb::Copy => ("Copy", "copy", "Ctrl+C"),
            Verb::Paste => ("Paste", "paste", if matches!(m.of, Of::Here(_)) { "Ctrl+V" } else { "" }),
            Verb::Rename => ("Rename", "rename", "F2"),
            Verb::Delete => ("Delete", "trash", "Del"),
            Verb::New => ("New folder", "plus", "Ctrl+Shift+N"),
            Verb::Undo => (undo, "undo", "Ctrl+Z"),
            Verb::CopyPath => ("Copy path", "link", if inside { "" } else { "Ctrl+Shift+C" }),
            Verb::Phone => ("Send to phone", "phone", ""),
            Verb::Show => (if inside { "Open in Explorer" } else { "Show in Explorer" }, "folder", ""),
            Verb::Terminal => ("Open in terminal", "window", ""),
            Verb::Hidden => ("Hidden files", "", "Ctrl+H"),
        };
        let glyph = if glyph.is_empty() { Glyph::BLANK } else { glyph.into() };
        MenuLine {
            label,
            glyph: Some(glyph),
            keys,
            strong: v == Verb::Open && !inside,
            checked: v == Verb::Hidden && self.shows_hidden(),
            // The first line of each kind.
            apart: match v {
                Verb::Cut | Verb::Rename | Verb::Show | Verb::Hidden => true,
                Verb::Copy => !m.verbs.contains(&Verb::Cut),
                Verb::Paste => matches!(m.of, Of::Folder(_)),
                Verb::CopyPath => matches!(m.of, Of::Here(_)) || (matches!(m.of, Of::Folder(_)) && !m.verbs.contains(&Verb::Paste)),
                Verb::Delete => !m.verbs.contains(&Verb::Rename),
                _ => false,
            },
            ..Default::default()
        }
    }
}

fn why_words(w: &Why) -> String {
    match w {
        Why::Gone => "This folder is not there any more".into(),
        Why::Denied => "You are not allowed to look into this folder".into(),
        Why::Away => "This drive or computer does not answer".into(),
        Why::Other(s) => s.clone(),
    }
}
/// What a screen reader says behind the name.
fn more(i: &Item, kind: &str, size: &str, when: &str, cut: bool) -> String {
    let mut s = kind.to_string();
    for part in [size, when] {
        if !part.is_empty() {
            s = format!("{s}, {part}");
        }
    }
    for (is, word) in [(i.hidden, "hidden"), (i.away, "not on this PC"), (cut, "cut")] {
        if is {
            s = format!("{s}, {word}");
        }
    }
    s
}
/// What is in the middle of the view comes first.
fn nearest(faces: &mut Faces, mut near: Vec<(f32, Want)>) {
    // Not every pass over a view paints the list.
    if near.is_empty() {
        return;
    }
    let mid = near.iter().map(|n| n.0).sum::<f32>() / near.len().max(1) as f32;
    near.sort_by(|a, b| (a.0 - mid).abs().total_cmp(&(b.0 - mid).abs()));
    faces.want(near.into_iter().map(|n| n.1).collect());
}
fn want(base: &Path, i: &Item, size: u32, thumb: bool) -> Want {
    Want { path: base.join(&i.name), folder: i.folder, away: i.away, changed: i.changed, size, thumb }
}
/// Of what is cut, or on its way to somewhere else.
fn paler(t: &Tokens, on: bool, s: TextStyle, pale: bool) -> TextStyle {
    let color = match t.contrast {
        _ if !pale => s.color,
        None => s.color.alpha(s.color.a * 0.45),
        // Such a theme has its own colour for this, and none of its colours is mixed with another.
        Some(c) if !on => c.disabled,
        Some(_) => s.color,
    };
    TextStyle { color, ..s }
}
fn name_field(ui: &mut Ui<Do>, r: Rect, l: &Line) {
    let text = l.text();
    ui.field(NAME, r, Field { label: "Name", text: &text, caret: l.caret(), select: Some(l.marked()), ..Default::default() }, Do::Name);
}
/// The picture of a thing inside `r`. Until it is there, and if there is none, a sign.
fn face(ui: &mut Ui<Do>, faces: &mut Faces, w: &Want, item: &Item, r: Rect, on: bool, pale: bool) {
    let t = *ui.t;
    let made = faces.get(w);
    let e = ending(&item.name);
    let sign = protocol_sign(match sort(&e) {
        _ if item.folder => "folder",
        Sort::Picture => "picture",
        Sort::Video => "video",
        Sort::Archive => "archive",
        _ => "file",
    });
    let col = ink(&t, on, if item.folder { Ink::Accent } else { Ink::Dim });
    let faded = if pale {
        0.35
    } else if item.hidden {
        0.5
    } else {
        1.0
    };
    ui.paint(|p| match &made {
        Some((b, thumb)) => {
            // One pixel of it is never more than one of the screen, or it would be soft.
            let k = (r.w / b.w as f32).min(r.h / b.h as f32).min(1.0 / p.scale);
            let at = r.center(b.w as f32 * k, b.h as f32 * k);
            if *thumb {
                p.image(b, at, t.round(5.0), faded);
                // Or a white page would have no end on a white window.
                p.stroke(at, t.round(5.0), 1.0, t.palette.line);
            } else {
                p.image_fit(b, at, faded);
            }
        }
        None => {
            let col = match t.contrast.filter(|_| pale) {
                Some(c) if !on => c.disabled,
                Some(_) => col,
                None => col.alpha(col.a * faded),
            };
            p.icon(sign, r, if w.thumb { 34.0 } else { r.h * 0.85 }, col)
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_in_a_file_has_a_frame_and_an_icon_has_none() {
        struct One(Arc<Pixels>);
        impl Pictures for One {
            fn want(&self, _: Vec<Want>) {}
            fn get(&self, _: &Want) -> Option<Arc<Pixels>> {
                Some(self.0.clone())
            }
        }
        let _drawing = system::prepare_thread().unwrap();
        let gfx = mantel_kit::compose::Gfx::new().unwrap();
        // How solid the very corner is. A frame is round there, and the window shines through.
        let corner = |name: &str, thumb: bool| {
            let mut faces = Faces::new(Arc::new(One(Arc::new(Pixels { width: 40, height: 40, bytes: vec![255; 40 * 40 * 4], thumb }))));
            let item = crate::made::item(name, 1, 1);
            let w = want(Path::new(r"C:\a"), &item, 40, true);
            let t = Tokens::new(true, mantel_kit::shapes::color::rgb(0x8b7cff));
            let mut st = State::default();
            let px = offscreen::picture(&gfx, &t, &mut st, (40.0, 40.0), 1.0, 0, &|_| {}, &mut |ui: &mut Ui<Do>| face(ui, &mut faces, &w, &item, rect(0.0, 0.0, 40.0, 40.0), false, false)).unwrap().0;
            px[3]
        };
        assert!(corner("boat.png", true) < 220 && corner("plan.pdf", true) < 220);
        assert_eq!(corner("boat.png", false), 255, "the icon that stands in for it");
    }
    #[test]
    fn columns_go_one_after_the_other() {
        let of = |w: f32| Columns::of(w, 20.0, 1.0);
        let wide = of(800.0);
        assert!(wide.changed.is_some() && wide.kind.is_some() && wide.size.is_some());
        let some = |w| [of(w).changed.is_some(), of(w).kind.is_some(), of(w).size.is_some()];
        assert_eq!((some(560.0), some(400.0), some(300.0)), ([true, false, true], [false, false, true], [false; 3]));
        for w in (200..1600).step_by(7).map(|w| w as f32) {
            for k in [1.0, 1.5, 2.25] {
                let c = Columns::of(w, 20.0 * k, k);
                let all: Vec<_> = [Some(c.name), c.changed, c.kind, c.size].into_iter().flatten().collect();
                assert!(all.windows(2).all(|p| p[0].0 + p[0].1 <= p[1].0) || c.name.1 == 20.0, "{c:?} in {w}");
                assert!(c.name.1 >= 70.0 || w < 330.0, "{c:?} in {w} at {k}");
            }
        }
    }
}
