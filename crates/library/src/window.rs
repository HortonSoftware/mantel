//! The one window: all files by day, and one of them large.
use crate::loader::{read, Loader, Want, LIMIT};
use crate::lock;
use crate::model::{Can, Entry, Model};
use crate::search::Query;
use crate::time::{clock, length, local, now, Day, MONTHS};
use mantel_kit::compose::{Align, Bitmap, Gfx, Painter, TextStyle};
use mantel_kit::shapes::color::Color;
use mantel_kit::shapes::{rect, Rect};
use mantel_kit::window::{prepare_process, run, App, Handle, Options, Window};
use mantel_kit::*;
use mantel_protocol::files::FileKind;
use mantel_protocol::Look;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
use windows::Win32::UI::WindowsAndMessaging::PostQuitMessage;

const GRID: &str = "files";
const SEARCH: &str = "search";
pub const SIZE: (f32, f32) = (980.0, 680.0);
const LEAST: (f32, f32) = (480.0, 360.0);
/// Over a picture, whatever is on it.
const SHADE: f32 = 0.62;

/// What all threads share.
#[derive(Default)]
pub struct Shared {
    pub model: Mutex<Model>,
    look: Mutex<Option<Look>>,
    /// The window, while there is one. Without a handle it is just being made.
    open: Mutex<Option<Option<Handle>>>,
    /// The file that somebody else wants to see large.
    want: Mutex<Option<u64>>,
}
impl Shared {
    pub fn repaint(&self) {
        if let Some(Some(w)) = *lock(&self.open) {
            w.repaint();
        }
    }
    /// How the bar looks now. None: as Windows says.
    pub fn look(&self, look: Option<Look>) {
        *lock(&self.look) = look;
        if let Some(Some(w)) = *lock(&self.open) {
            w.look(look);
        }
    }
}

/// What the window has others do. None of it waits; what became of it is in the model later.
pub trait Hands: Send + Sync {
    fn show(&self, e: &Entry);
    /// By the module it belongs to, which knows best in which forms.
    fn copy(&self, e: &Entry);
    fn copy_all(&self, window: Handle, paths: Vec<PathBuf>);
    /// Whether a phone is there that takes so many files.
    fn phone_takes(&self, files: usize) -> bool;
    fn to_phone(&self, paths: Vec<PathBuf>);
    /// The person has agreed.
    fn delete(&self, all: Vec<Arc<Entry>>);
    fn draw(&self, with: &str, e: &Entry);
    fn play(&self, e: &Entry);
    fn drag(&self, window: Handle, paths: Vec<PathBuf>);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    Open,
    Draw,
    Copy,
    Show,
    Phone,
    Delete,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Search,
    ClearSearch,
    /// Beside the files, or a span of them.
    Grid,
    File(u64),
    Verb(Verb),
    Unchoose,
    Back,
    Step(isize),
    Play,
    Line(usize),
    Dismiss,
    Delete,
}

/// What is shown right now, worked out once for each change.
#[derive(Default)]
struct Shown {
    of: Option<(u64, String, Day)>,
    rows: Vec<Arc<Entry>>,
    /// The days, and how many files each has.
    days: Vec<(Day, usize)>,
    cells: Option<(CellsFor, Rc<Cells>)>,
}
type CellsFor = (u32, u32);
/// What can be done, and what it is called.
type Verbs = Vec<(Verb, &'static str)>;

pub struct Page {
    shared: Arc<Shared>,
    hands: Arc<dyn Hands>,
    pub loader: Loader,
    wanted: Vec<Want>,
    pub line: Line,
    shown: Shown,
    chosen: HashSet<u64>,
    /// From where the Shift key marks.
    anchor: Option<u64>,
    /// The file that is large, and its place, in case it goes.
    large: Option<(u64, usize)>,
    menu: Option<(f32, f32, Verbs)>,
    asked: Option<Vec<Arc<Entry>>>,
    /// For a second click on the same file.
    click: Option<(u64, Instant)>,
    /// Milliseconds since 1970. Pictures of the window need it to stand still.
    pub clock: fn() -> u64,
}

impl Page {
    pub fn new(shared: Arc<Shared>, hands: Arc<dyn Hands>) -> Page {
        let told = shared.clone();
        Page {
            loader: Loader::new(LIMIT, Arc::new(read), Arc::new(move || told.repaint())),
            shared,
            hands,
            wanted: vec![],
            line: Line::default(),
            shown: Shown::default(),
            chosen: HashSet::new(),
            anchor: None,
            large: None,
            menu: None,
            asked: None,
            click: None,
            clock: now,
        }
    }

    /// Bring what is shown up to date with what there is.
    fn sync(&mut self) {
        for k in self.loader.take() {
            lock(&self.shared.model).gone(k);
            self.wanted.clear();
        }
        let today = local((self.clock)()).0;
        let model = lock(&self.shared.model);
        let of = (model.version, self.line.text(), today);
        if self.shown.of.as_ref() != Some(&of) {
            let query = Query::new(&of.1, today);
            let all = model.all();
            let rows: Vec<Arc<Entry>> = all.iter().filter(|e| query.fits(e)).cloned().collect();
            let mut days: Vec<(Day, usize)> = vec![];
            for e in &rows {
                match days.last_mut() {
                    Some((d, n)) if *d == e.day => *n += 1,
                    _ => days.push((e.day, 1)),
                }
            }
            if !self.chosen.is_empty() {
                let there: HashSet<u64> = rows.iter().map(|e| e.key).collect();
                self.chosen.retain(|k| there.contains(k));
            }
            self.shown = Shown { of: Some(of), rows, days, cells: None };
            if let Some((k, at)) = self.large {
                let rows = &self.shown.rows;
                // When it goes, the next one takes its place.
                self.large = rows.iter().position(|e| e.key == k).map(|i| (k, i)).or_else(|| rows.get(at.min(rows.len().saturating_sub(1))).map(|e| (e.key, at.min(rows.len() - 1))));
            }
        }
        drop(model);
        let mut want = lock(&self.shared.want);
        if let Some(i) = want.and_then(|k| self.place(k)) {
            self.large = want.take().map(|k| (k, i));
            (self.menu, self.asked) = (None, None);
        }
    }
    fn place(&self, key: u64) -> Option<usize> {
        self.shown.rows.iter().position(|e| e.key == key)
    }
    fn can(&self, e: &Entry) -> Can {
        lock(&self.shared.model).can(&e.module)
    }
    /// What a command is for: the large one, all that are chosen, or the one with the focus.
    fn targets(&self, st: &State) -> Vec<Arc<Entry>> {
        let rows = &self.shown.rows;
        if let Some((_, i)) = self.large {
            return rows.get(i).cloned().into_iter().collect();
        }
        if !self.chosen.is_empty() {
            return rows.iter().filter(|e| self.chosen.contains(&e.key)).cloned().collect();
        }
        let grid = Id::from(GRID);
        st.focus().and_then(|f| rows.iter().find(|e| grid.with(e.key) == f)).cloned().into_iter().collect()
    }
    /// What can be done with these, as a menu would say it.
    fn verbs(&self, of: &[Arc<Entry>]) -> Verbs {
        let one = if let [e] = of { Some(e) } else { None };
        let mut out = vec![];
        if one.is_some() && self.large.is_none() {
            out.push((Verb::Open, "Open"));
        }
        if one.is_some_and(|e| e.file.kind == FileKind::Picture) && lock(&self.shared.model).draws().is_some() {
            out.push((Verb::Draw, "Draw"));
        }
        if !of.is_empty() {
            out.push((Verb::Copy, "Copy"));
        }
        if one.is_some_and(|e| self.can(e).show) {
            out.push((Verb::Show, "Show in folder"));
        }
        if self.hands.phone_takes(of.len()) {
            out.push((Verb::Phone, "Send to phone"));
        }
        if !of.is_empty() && of.iter().all(|e| self.can(e).delete) {
            out.push((Verb::Delete, "Delete"));
        }
        out
    }
    fn verb(&mut self, v: Verb, st: &mut State, window: Handle) {
        let of = self.targets(st);
        if !self.verbs(&of).iter().any(|(x, _)| *x == v) {
            return;
        }
        lock(&self.shared.model).trouble = None;
        match v {
            Verb::Open => self.enlarge(of[0].key),
            Verb::Draw => {
                let with = lock(&self.shared.model).draws();
                with.iter().for_each(|w| self.hands.draw(w, &of[0]));
            }
            Verb::Copy if of.len() == 1 && self.can(&of[0]).copy => self.hands.copy(&of[0]),
            Verb::Copy => self.hands.copy_all(window, paths(&of)),
            Verb::Show => self.hands.show(&of[0]),
            Verb::Phone => self.hands.to_phone(paths(&of)),
            Verb::Delete => self.asked = Some(of),
        }
    }
    fn enlarge(&mut self, key: u64) {
        self.large = self.place(key).map(|i| (key, i));
    }
    fn back(&mut self, st: &mut State, keys: bool) {
        if let Some((_, i)) = self.large.take() {
            st.go_to(GRID, i, keys);
        }
    }
    fn step(&mut self, by: isize) {
        let last = self.shown.rows.len() as isize - 1;
        if let Some((_, i)) = self.large.filter(|_| last >= 0) {
            let i = (i as isize).saturating_add(by).clamp(0, last) as usize;
            self.large = Some((self.shown.rows[i].key, i));
        }
    }
    fn span(&mut self, from: usize, to: usize) {
        let rows = &self.shown.rows;
        let (a, b) = (from.min(to), from.max(to));
        self.chosen = rows.iter().take(b + 1).skip(a).map(|e| e.key).collect();
    }
    fn toggle(&mut self, key: u64) {
        if !self.chosen.remove(&key) {
            self.chosen.insert(key);
        }
        self.anchor = Some(key);
    }
    fn pressed(&mut self, key: u64, way: Way) {
        let Some(i) = self.place(key) else { return };
        match way {
            Way::Pointer(m) if m.shift => {
                let from = self.anchor.and_then(|a| self.place(a)).unwrap_or(i);
                self.anchor = Some(self.shown.rows[from].key);
                self.span(from, i);
            }
            Way::Pointer(m) if m.ctrl => self.toggle(key),
            Way::Pointer(_) => {
                let quick = Duration::from_millis(unsafe { GetDoubleClickTime() } as u64);
                if self.click.take().is_some_and(|(k, t)| k == key && t.elapsed() <= quick) {
                    self.chosen.clear();
                    return self.enlarge(key);
                }
                self.click = Some((key, Instant::now()));
                self.chosen = HashSet::from([key]);
                self.anchor = Some(key);
            }
            Way::Key(Key::Space, _) => self.toggle(key),
            _ => self.enlarge(key),
        }
    }
    fn searched(&mut self, st: &mut State) {
        st.scroll_to(GRID, 0.0);
    }

    fn grid(&mut self, ui: &mut Ui<Do>, area: Rect, wants: &mut Vec<Want>) {
        let t = *ui.t;
        let (edge, gap, tight) = (t.space(Space::Edge), t.space(Space::Gap), t.space(Space::Tight));
        let mut a = rect(area.x + edge, area.y + 2.0, area.w - 2.0 * edge, area.h - 2.0);
        let mut bar = a.cut_top(t.height(Height::Field));
        a.cut_top(tight);
        // What can be done with the chosen ones is on the right, and only then.
        if !self.chosen.is_empty() {
            let of: Vec<_> = self.shown.rows.iter().filter(|e| self.chosen.contains(&e.key)).cloned().collect();
            let size = t.height(Height::Control);
            ui.icon_button("unchoose", bar.cut_right(size).center(size, size), "close", "Choose none", false, Do::Unchoose);
            for (v, name) in self.verbs(&of).into_iter().rev().filter(|(v, _)| *v != Verb::Open) {
                let r = bar.cut_right(size + 2.0);
                ui.icon_button(Id::from("verb").with(v as u64), rect(r.x, r.cy() - size / 2.0, size, size), glyph(v), name, false, Do::Verb(v));
            }
            let words = format!("{} chosen", of.len());
            let r = bar.cut_right(ui.width(&words, Type::Body) + 12.0);
            ui.text(r, &words, Type::Body, Ink::Dim);
            bar.cut_right(tight);
        }
        let text = self.line.text();
        let field = bar.cut_left(bar.w.min(320.0));
        ui.field(SEARCH, field, Field { label: "Search", glyph: Some("search".into()), text: &text, caret: self.line.caret(), select: Some(self.line.marked()), ..Default::default() }, Do::Search);
        if !text.is_empty() {
            let h = field.h;
            ui.icon_button("clear", rect(field.right() - h, field.y, h, h).center(h - 10.0, h - 10.0), "close", "Clear the search", false, Do::ClearSearch);
        }
        self.trouble(ui, &mut a);
        if self.shown.rows.is_empty() {
            let words = if text.is_empty() { "No pictures or videos yet" } else { "Nothing found" };
            let (size, line) = (32.0, t.line(Type::Body));
            let mid = a.center(a.w, size + gap + line);
            ui.paint(|p| icon(p, if text.is_empty() { "library" } else { "search" }, rect(mid.x, mid.y, mid.w, size), size, t.ink(Ink::Faint)));
            return ui.text_as(rect(mid.x, mid.y + size + gap, mid.w, line), words, Type::Body, Ink::Dim, Align::Center);
        }
        // Room for the scroll bar.
        let view = rect(a.x, a.y, a.w - 6.0, a.h);
        let k = t.text_scale;
        let made: CellsFor = (view.w.to_bits(), k.to_bits());
        let below = t.line(Type::Caption) + 6.0;
        let days = &self.shown.days;
        if self.shown.cells.as_ref().is_none_or(|c| c.0 != made) {
            let parts: Vec<usize> = days.iter().map(|d| d.1).collect();
            self.shown.cells = Some((made, Rc::new(Cells::new(view.w, 176.0, 0.64, below, 14.0, t.line(Type::Strong) + 18.0, &parts))));
        }
        let Some((_, cells)) = &self.shown.cells else { return };
        let (rows, chosen, loader) = (&self.shown.rows, &self.chosen, &self.loader);
        let today = self.shown.of.as_ref().map_or(Day(0), |o| o.2);
        let radius = t.corner(Corner::Inner);
        let mut near = vec![];
        let head = |ui: &mut Ui<Do>, i: usize, r: Rect| ui.text(rect(r.x, r.y + 6.0, r.w, r.h - 12.0), &days[i].0.said(today), Type::Label, Ink::Dim);
        ui.grid(GRID, view, "Pictures and videos", cells, &|i| rows[i].key, Do::Grid, head, |ui, i, id, r| {
            let e = &rows[i];
            let face = rect(r.x, r.y, r.w, r.h - below);
            near.push((i, face));
            let on = chosen.contains(&e.key);
            tile(ui, loader, e, face, radius, on);
            let time = clock(e.minute);
            let style = t.style(Type::Caption, if on { Ink::Text } else { Ink::Dim });
            ui.paint(|p| p.text(&time, rect(face.x + 6.0, face.bottom() + 2.0, face.w - 12.0, below - 4.0), style));
            ui.cell(id, r, radius, &said(e), &more(e), on, Do::File(e.key));
        });
        // The nearest to the middle first.
        let mid = near.iter().map(|n| n.1.cy()).sum::<f32>() / near.len().max(1) as f32;
        near.sort_by(|a, b| (a.1.cy() - mid).abs().total_cmp(&(b.1.cy() - mid).abs()));
        let s = ui.scale();
        let (w, h) = near.first().map_or((0.0, 0.0), |n| (n.1.w * s, n.1.h * s));
        let share = self.loader.share(near.len(), w as u32, h as u32);
        wants.extend(near.iter().map(|(i, _)| want(&rows[*i], false, w * share, h * share)));
    }

    fn one(&mut self, ui: &mut Ui<Do>, area: Rect, i: usize, wants: &mut Vec<Want>) {
        let t = *ui.t;
        let Some(e) = self.shown.rows.get(i).cloned() else { return };
        let (edge, gap, tight) = (t.space(Space::Edge), t.space(Space::Gap), t.space(Space::Tight));
        let mut a = rect(area.x + edge, area.y + 2.0, area.w - 2.0 * edge, area.h - edge - 2.0);
        let mut bar = a.cut_top(t.height(Height::Field).max(t.line(Type::Strong) + t.line(Type::Caption)));
        a.cut_top(gap);
        let size = t.height(Height::Control);
        let back = bar.cut_left(size);
        ui.icon_button("back", back.center(size, size), "back", "Back", false, Do::Back);
        bar.cut_left(tight);
        for (v, name) in self.verbs(std::slice::from_ref(&e)).into_iter().rev() {
            if v == Verb::Draw {
                bar.cut_right(tight);
                let b = Button::new(name).glyph(glyph(v));
                let r = bar.cut_right(ui.button_width(&b));
                ui.button("draw", r.center(r.w, size), b, Do::Verb(v));
            } else {
                let r = bar.cut_right(size + 2.0);
                ui.icon_button(Id::from("verb").with(v as u64), rect(r.x, r.cy() - size / 2.0, size, size), glyph(v), name, false, Do::Verb(v));
            }
        }
        bar.cut_right(gap);
        let (one, two) = (t.line(Type::Strong), t.line(Type::Caption));
        let y = bar.cy() - (one + two) / 2.0;
        ui.text(rect(bar.x, y, bar.w, one), &e.file.name, Type::Strong, Ink::Text);
        let (year, month, day) = e.day.parts();
        let mut facts = format!("{} {day}, {year}, {}", MONTHS[month as usize - 1], clock(e.minute));
        if e.file.width > 0 {
            facts += &format!("  \u{b7}  {} \u{d7} {}", e.file.width, e.file.height);
        }
        if let Some(s) = e.file.seconds {
            facts += &format!("  \u{b7}  {}", length(s));
        }
        ui.text(rect(bar.x, y + one, bar.w, two), &facts, Type::Caption, Ink::Dim);
        self.trouble(ui, &mut a);

        let video = e.file.kind == FileKind::Video;
        let s = ui.scale();
        let (fw, fh) = (e.file.width.max(1) as f32, e.file.height.max(1) as f32);
        // One pixel of it is never more than one of the screen, except for a video, of which there is only a small picture.
        let most = if video { f32::INFINITY } else { 1.0 / s };
        let k = (a.w / fw).min(a.h / fh).min(most);
        let r = a.center(fw * k, fh * k);
        let radius = t.corner(Corner::Inner).min(r.h / 4.0).min(r.w / 4.0);
        let sharp = self.loader.picture(e.key, true);
        let bad = self.loader.unreadable(e.key, true);
        // Until it is there, the small one.
        match sharp.or_else(|| self.loader.picture(e.key, false)) {
            Some(b) => ui.paint(|p| {
                p.image(&b, r, radius, 1.0);
                p.stroke(r, radius, 1.0, t.palette.line);
            }),
            None => {
                ui.surface(r, Corner::Inner, Fill::Well);
                if bad && !video {
                    ui.text_as(a.center(a.w, t.line(Type::Body)), "This picture cannot be read", Type::Body, Ink::Dim, Align::Center);
                }
            }
        }
        ui.picture(Id::from("large").with(e.key), r, &format!("{}, {}", said(&e), more(&e)));
        wants.push(want(&e, true, r.w * s, r.h * s));
        if video {
            let b = Button::primary("Play").glyph("play");
            ui.button("play", a.center(ui.button_width(&b), size), b, Do::Play);
        }
        let side = |x: f32| rect(x, a.cy() - 24.0, 40.0, 48.0);
        for (id, g, name, x, by) in [("previous", "chevron-left", "Newer", a.x, -1), ("next", "chevron-right", "Older", a.right() - 40.0, 1)] {
            if (by < 0 && i > 0) || (by > 0 && i + 1 < self.shown.rows.len()) {
                let r = side(x);
                let col = t.palette.solid.alpha(SHADE);
                ui.paint(|p| p.fill(r, radius, col));
                ui.icon_button(id, r, g, name, false, Do::Step(by));
            }
        }
    }
    /// What went wrong, until something is done again.
    fn trouble(&self, ui: &mut Ui<Do>, a: &mut Rect) {
        let why = lock(&self.shared.model).trouble.clone();
        if let Some(why) = why {
            ui.note(a, Tone::Bad, &why);
        }
    }
    fn popups(&self, ui: &mut Ui<Do>, area: Rect) {
        let t = *ui.t;
        if let Some((x, y, verbs)) = &self.menu {
            let keys = |v: Verb| match v {
                Verb::Open => "Enter",
                Verb::Copy => "Ctrl+C",
                Verb::Delete => "Delete",
                _ => "",
            };
            let lines: Vec<MenuLine> = verbs
                .iter()
                .map(|(v, name)| MenuLine { label: name, glyph: Some(glyph(*v).into()), keys: keys(*v), danger: *v == Verb::Delete, apart: *v == Verb::Delete, ..Default::default() })
                .collect();
            let (w, h) = ui.menu_size(&lines);
            let r = rect(x.min(area.right() - w - 8.0).max(8.0), y.min(area.bottom() - h - 8.0).max(8.0), w, h);
            ui.popup("menu", r, Do::Dismiss, |ui| ui.menu("lines", r, "Actions", &lines, Do::Line));
        }
        if let Some(of) = &self.asked {
            let words = question(of);
            let edge = t.space(Space::Edge) + 4.0;
            let (yes, no) = (Button::danger("Delete"), Button::new("Cancel"));
            let line = t.line(Type::Heading).max(t.height(Height::Small));
            let w = (ui.width(&words, Type::Heading) + 2.0 * edge + 8.0).max(320.0).min(area.w - 32.0);
            let r = area.center(w, line + t.space(Space::Wide) + t.height(Height::Control) + 2.0 * edge);
            ui.popup("ask", r, Do::Dismiss, |ui| {
                let mut a = r.inset(edge, edge);
                ui.text(a.cut_top(line), &words, Type::Heading, Ink::Text);
                let mut low = a.cut_bottom(t.height(Height::Control));
                let (y, n) = (ui.button_width(&yes), ui.button_width(&no));
                let yes_at = low.cut_right(y);
                low.cut_right(t.space(Space::Tight));
                // The one that does no harm comes first for the keyboard.
                ui.button("no", low.cut_right(n), no, Do::Dismiss);
                ui.button("yes", yes_at, yes, Do::Delete);
            });
        }
    }
}

fn paths(of: &[Arc<Entry>]) -> Vec<PathBuf> {
    of.iter().map(|e| PathBuf::from(&e.file.path)).collect()
}
fn glyph(v: Verb) -> &'static str {
    match v {
        Verb::Open => "open",
        Verb::Draw => "pen",
        Verb::Copy => "copy",
        Verb::Show => "folder",
        Verb::Phone => "phone",
        Verb::Delete => "trash",
    }
}
fn question(of: &[Arc<Entry>]) -> String {
    let videos = of.iter().filter(|e| e.file.kind == FileKind::Video).count();
    match (of.len(), videos) {
        (1, 1) => "Delete this video for good?".into(),
        (1, _) => "Delete this picture for good?".into(),
        (n, 0) => format!("Delete {n} pictures for good?"),
        (n, v) if n == v => format!("Delete {n} videos for good?"),
        (n, _) => format!("Delete {n} files for good?"),
    }
}
/// For screen readers: the name, and what it is.
fn said(e: &Entry) -> String {
    format!("{}, {}", e.file.name, if e.file.kind == FileKind::Video { "video" } else { "picture" })
}
fn more(e: &Entry) -> String {
    let (_, m, d) = e.day.parts();
    let when = format!("{} {d}, {}", MONTHS[m as usize - 1], clock(e.minute));
    e.file.seconds.map_or(when.clone(), |s| format!("{when}, {}", length(s)))
}
fn want(e: &Entry, large: bool, w: f32, h: f32) -> Want {
    let thumb = e.file.thumb.as_ref().map(PathBuf::from).filter(|t| mantel_protocol::files::on_drive(t));
    let video = e.file.kind == FileKind::Video;
    // Up to a whole number of eight, so that a window that is being resized does not read everything again at every step.
    let up = |v: f32| ((v / 8.0).ceil() as u32 * 8).max(8);
    let path = PathBuf::from(&e.file.path);
    Want { key: e.key, large, path, thumb: thumb.filter(|_| video || !large), w: up(w), h: up(h), fill: !large }
}
fn icon(p: &mut Painter, name: &str, r: Rect, size: f32, col: Color) {
    if let Some(c) = mantel_protocol::glyph::find(name) {
        p.icon(c, r, size, col);
    }
}
fn tile(ui: &mut Ui<Do>, loader: &Loader, e: &Entry, r: Rect, radius: f32, chosen: bool) {
    let t = *ui.t;
    let picture: Option<Rc<Bitmap>> = loader.picture(e.key, false);
    let video = e.file.kind == FileKind::Video;
    ui.surface(r, Corner::Inner, Fill::Well);
    let (accent, on) = (t.ink(Ink::Accent), t.ink(Ink::OnAccent));
    ui.paint(|p| {
        match &picture {
            Some(b) => {
                // Cut to the shape of the place, unless hardly half of it would be left.
                let (kw, kh) = (r.w / b.w as f32, r.h / b.h as f32);
                if kw.max(kh) > kw.min(kh) * 1.9 {
                    let k = kw.min(kh).min(1.0 / p.scale * 1.5);
                    p.image(b, r.center(b.w as f32 * k, b.h as f32 * k), t.round(2.0), 1.0);
                } else {
                    p.image(b, r, radius, 1.0);
                }
            }
            None if video || loader.unreadable(e.key, false) => icon(p, if video { "video" } else { "picture" }, r, 26.0, t.ink(Ink::Faint)),
            None => {}
        }
        // Or a white page would have no end on a white window.
        p.stroke(r, radius, 1.0, t.palette.line);
        if let Some(s) = e.file.seconds.filter(|_| video) {
            let words = length(s);
            let (size, weight) = t.font(Type::Caption);
            let w = p.measure(&words, size, weight).ceil() + 26.0;
            let h = t.line(Type::Caption) + 4.0;
            let a = rect(r.x + 6.0, r.bottom() - h - 6.0, w, h);
            p.fill(a, h / 2.0, Color::BLACK.alpha(SHADE));
            icon(p, "play", rect(a.x + 6.0, a.y, 10.0, h), 9.0, Color::WHITE);
            p.text(&words, rect(a.x + 19.0, a.y, a.w - 19.0, h), TextStyle { color: Color::WHITE, ..t.style(Type::Caption, Ink::Text) });
        }
        if chosen {
            p.stroke(r, radius, 3.0, accent);
            let c = rect(r.right() - 28.0, r.y + 8.0, 20.0, 20.0);
            p.circle(c.cx(), c.cy(), 10.0, accent);
            icon(p, "check", c, 11.0, on);
        }
    });
}

impl App for Page {
    type Action = Do;
    fn view(&mut self, ui: &mut Ui<Do>, area: Rect) {
        self.sync();
        let mut wants = vec![];
        match self.large {
            Some((_, i)) => self.one(ui, area, i, &mut wants),
            None => self.grid(ui, area, &mut wants),
        }
        if wants != self.wanted {
            self.loader.want(wants.clone());
            self.wanted = wants;
        }
        self.popups(ui, area);
        // "Today" is another day after midnight.
        if self.large.is_none() && !self.shown.rows.is_empty() {
            let at = (self.clock)();
            ui.wake(at + (1440 - local(at).1 as u64) * 60_000);
        }
    }
    fn act(&mut self, act: Act<Do>, st: &mut State, window: Handle) {
        // Whoever is busy here no longer waits for the one that was asked for elsewhere.
        *lock(&self.shared.want) = None;
        let keys = matches!(st.way(), Way::Key(..));
        match (act.action, act.value) {
            (Do::Search, Some(Value::Letter(at, mark))) => self.line.go(at, mark),
            (Do::Search, Some(Value::Text(s))) => {
                self.line = Line::new(&s);
                self.searched(st);
            }
            (Do::Search, _) => {}
            (Do::ClearSearch, _) => {
                self.line = Line::default();
                self.searched(st);
                st.set_focus(SEARCH, false);
            }
            (Do::Grid, Some(Value::Span(from, to))) => {
                let rows = &self.shown.rows;
                // Goes on from where it began, as long as nobody has been elsewhere.
                let going = self.anchor.and_then(|a| self.place(a)).filter(|a| self.chosen.len() == a.abs_diff(from) + 1 && rows.get(from).is_some_and(|e| self.chosen.contains(&e.key)));
                let start = going.unwrap_or(from);
                self.anchor = rows.get(start).map(|e| e.key);
                self.span(start, to);
            }
            (Do::Grid | Do::Unchoose, _) => self.chosen.clear(),
            (Do::File(key), _) => self.pressed(key, st.way()),
            (Do::Verb(v), _) => self.verb(v, st, window),
            (Do::Back, _) => self.back(st, keys),
            (Do::Step(by), _) => self.step(by),
            (Do::Play, _) => self.targets(st).iter().for_each(|e| self.hands.play(e)),
            (Do::Line(i), _) => {
                let verb = self.menu.take().and_then(|m| m.2.get(i).map(|v| v.0));
                verb.into_iter().for_each(|v| self.verb(v, st, window));
            }
            (Do::Dismiss, _) => (self.menu, self.asked) = (None, None),
            (Do::Delete, _) => {
                if let Some(of) = self.asked.take() {
                    self.chosen.clear();
                    self.hands.delete(of);
                }
            }
        }
    }
    fn key(&mut self, key: Key, m: Mods, st: &mut State, window: Handle) -> bool {
        if self.menu.is_some() || self.asked.is_some() {
            return false;
        }
        let typing = self.large.is_none() && st.focus() == Some(SEARCH.into());
        let text = !self.line.text().is_empty();
        match key {
            Key::Char('f') if m.ctrl => {
                self.large = None;
                self.line.key(Key::Char('a'), m);
                st.set_focus(SEARCH, true);
            }
            Key::Char('c') if m.ctrl && !typing => self.verb(Verb::Copy, st, window),
            Key::Delete if !typing => self.verb(Verb::Delete, st, window),
            _ if self.large.is_some() => match key {
                Key::Escape | Key::Backspace => self.back(st, true),
                Key::Left | Key::Up | Key::PageUp => self.step(-1),
                Key::Right | Key::Down | Key::PageDown => self.step(1),
                Key::Home => self.step(isize::MIN),
                Key::End => self.step(isize::MAX),
                Key::Enter => self.targets(st).iter().filter(|e| e.file.kind == FileKind::Video).for_each(|e| self.hands.play(e)),
                _ => return false,
            },
            Key::Escape if text && (typing || self.chosen.is_empty()) => {
                self.line = Line::default();
                self.searched(st);
            }
            Key::Escape if !typing => {
                let some = !self.chosen.is_empty();
                self.chosen.clear();
                return some;
            }
            Key::Char('a') if m.ctrl && !typing => self.chosen = self.shown.rows.iter().map(|e| e.key).collect(),
            Key::Down | Key::Enter | Key::Escape if typing => st.go_to(GRID, 0, true),
            Key::Down | Key::Up | Key::Left | Key::Right | Key::Home | Key::End if !typing => st.go_to(GRID, 0, true),
            Key::Char('v') if m.ctrl && typing => {
                let Some(s) = window.copied() else { return false };
                self.line.insert(s.trim());
                self.searched(st);
            }
            Key::Char(_) if !m.ctrl && !typing => {
                st.set_focus(SEARCH, true);
                self.line.key(key, m);
                self.searched(st);
            }
            _ if typing => {
                let was = self.line.text();
                if !self.line.key(key, m) {
                    return false;
                }
                if self.line.text() != was {
                    self.searched(st);
                }
            }
            _ => return false,
        }
        true
    }
    fn menu(&mut self, _: Id, action: Do, x: f32, y: f32) {
        let Do::File(key) = action else { return };
        if !self.chosen.contains(&key) {
            self.chosen = HashSet::from([key]);
            self.anchor = Some(key);
        }
        let of: Vec<_> = self.shown.rows.iter().filter(|e| self.chosen.contains(&e.key)).cloned().collect();
        self.menu = Some((x, y, self.verbs(&of)));
    }
    fn drag(&mut self, _: Id, action: Do, _: &mut State, window: Handle) {
        let Do::File(key) = action else { return };
        // One that is not chosen goes alone.
        if !self.chosen.contains(&key) {
            self.chosen = HashSet::from([key]);
            self.anchor = Some(key);
        }
        let of: Vec<_> = self.shown.rows.iter().filter(|e| self.chosen.contains(&e.key)).cloned().collect();
        self.hands.drag(window, paths(&of));
    }
    fn closed(&mut self) {
        // SAFETY: ends the loop of this thread, which has no other window.
        unsafe { PostQuitMessage(0) };
    }
}

/// Shows the window, or brings the one that is there to the front. `file` is shown large as soon as it is known. `then` runs once the
/// window is there, when older files can be asked for.
pub fn open(shared: &Arc<Shared>, hands: Arc<dyn Hands>, file: Option<u64>, then: impl FnOnce() + Send + 'static) {
    *lock(&shared.want) = file;
    let mut open = lock(&shared.open);
    if let Some(there) = *open {
        if let Some(w) = there {
            w.front();
            w.repaint();
        }
        return;
    }
    *open = Some(None);
    drop(open);
    let shared = shared.clone();
    std::thread::spawn(move || {
        lock(&shared.model).open(true);
        then();
        if let Err(e) = show(&shared, hands) {
            eprintln!("The window could not be opened: {}", e.message());
        }
        lock(&shared.model).open(false);
        *lock(&shared.open) = None;
    });
}
fn show(shared: &Arc<Shared>, hands: Arc<dyn Hands>) -> windows::core::Result<()> {
    prepare_process();
    let _drawing = system::prepare_thread()?;
    let gfx = Gfx::new()?;
    let look = *lock(&shared.look);
    let options = Options { title: "Library".into(), size: SIZE, least: LEAST, look, ..Options::default() };
    let window = Window::new(&gfx, options, Page::new(shared.clone(), hands))?;
    *lock(&shared.open) = Some(Some(window.handle()));
    // The look may have changed since it was read.
    window.handle().look(*lock(&shared.look));
    window.show();
    run()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::{file, Module};
    use mantel_protocol::files::{File, Files};
    use mantel_protocol::phone::MOST;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

    /// Writes down what it was told to do.
    #[derive(Default)]
    struct Told(Mutex<Vec<String>>, AtomicBool);
    impl Told {
        fn say(&self, what: &str, ids: impl Iterator<Item = u64>) {
            lock(&self.0).push(format!("{what} {}", ids.map(|i| i.to_string()).collect::<Vec<_>>().join(" ")).trim().into());
        }
    }
    impl Hands for Told {
        fn show(&self, e: &Entry) {
            self.say("show", [e.file.id].into_iter())
        }
        fn copy(&self, e: &Entry) {
            self.say("copy", [e.file.id].into_iter())
        }
        fn copy_all(&self, _: Handle, p: Vec<PathBuf>) {
            self.say("copy all", numbers(&p).into_iter())
        }
        fn phone_takes(&self, files: usize) -> bool {
            self.1.load(Relaxed) && files <= MOST
        }
        fn to_phone(&self, p: Vec<PathBuf>) {
            self.say("to phone", numbers(&p).into_iter())
        }
        fn delete(&self, all: Vec<Arc<Entry>>) {
            self.say("delete", all.iter().map(|e| e.file.id))
        }
        fn draw(&self, with: &str, e: &Entry) {
            self.say(&format!("draw with {with}"), [e.file.id].into_iter())
        }
        fn play(&self, e: &Entry) {
            self.say("play", [e.file.id].into_iter())
        }
        fn drag(&self, _: Handle, p: Vec<PathBuf>) {
            self.say("drag", numbers(&p).into_iter())
        }
    }
    fn numbers(p: &[PathBuf]) -> Vec<u64> {
        p.iter().map(|p| p.file_stem().unwrap().to_string_lossy().parse().unwrap()).collect()
    }

    const AREA: Rect = Rect { x: 0.0, y: 40.0, w: 900.0, h: 600.0 };
    const NONE: Mods = Mods { shift: false, ctrl: false, alt: false, repeat: false };
    const CTRL: Mods = Mods { ctrl: true, ..NONE };
    const SHIFT: Mods = Mods { shift: true, ..NONE };

    /// The page worked the way the window does it, without a window.
    struct Desk {
        gfx: Rc<Gfx>,
        st: State,
        page: Page,
        rec: Record<Do>,
        told: Arc<Told>,
        _drawing: system::Drawing,
    }
    impl Desk {
        fn new(files: Files) -> Desk {
            let drawing = system::prepare_thread().unwrap();
            let (shared, told) = (Arc::new(Shared::default()), Arc::new(Told::default()));
            {
                let mut m = lock(&shared.model);
                m.open(true);
                m.module("capture", Can { list: true, show: true, copy: true, delete: true, draw: true });
                m.latest("capture", files);
            }
            let mut page = Page::new(shared, told.clone());
            // There are no such files, and that is not what this is about.
            page.loader = Loader::new(LIMIT, Arc::new(|_| crate::loader::Got::Unreadable), Arc::new(|| ()));
            page.clock = || 5_000_000;
            let mut d = Desk { gfx: Gfx::new().unwrap(), st: State::default(), page, rec: Record::default(), told, _drawing: drawing };
            d.pass();
            d
        }
        fn pass(&mut self) {
            let page = &mut self.page;
            let t = Tokens::new(true, mantel_kit::shapes::color::rgb(0x8b7cff));
            self.rec = offscreen::record(&self.gfx, &t, &mut self.st, 0, &mut |ui| page.view(ui, AREA)).unwrap();
        }
        fn after(&mut self, s: Step<Do>) {
            let w = Handle::default();
            if let Some((id, a, x, y)) = s.menu {
                self.page.menu(id, a, x, y);
            }
            if let Some(a) = s.act {
                self.page.act(a, &mut self.st, w);
            }
            if let Some((id, a)) = s.drag {
                self.page.drag(id, a, &mut self.st, w);
            }
            self.pass();
        }
        fn press(&mut self, k: Key, m: Mods) {
            let s = self.st.key(&self.rec, k, m);
            if s.used {
                return self.after(s);
            }
            self.page.key(k, m, &mut self.st, Handle::default());
            self.pass();
        }
        fn click(&mut self, name: &str, m: Mods) {
            let s = self.rec.spots.iter().rev().find(|s| s.name.starts_with(name)).unwrap_or_else(|| panic!("no {name}"));
            let r = self.rec.place(s, &self.st);
            let down = self.st.pointer_down(&self.rec, r.cx(), r.cy(), m);
            self.after(down);
            let up = self.st.pointer_up(&self.rec, r.cx(), r.cy());
            self.after(up);
        }
        fn chosen(&self) -> Vec<u64> {
            self.page.shown.rows.iter().filter(|e| self.page.chosen.contains(&e.key)).map(|e| e.file.id).collect()
        }
        fn focus(&self) -> String {
            self.st.focus().and_then(|f| self.rec.spot(f)).map_or_else(String::new, |s| s.name.clone())
        }
        fn has(&self, name: &str) -> bool {
            self.rec.spots.iter().any(|s| s.name.starts_with(name))
        }
        fn told(&self) -> Vec<String> {
            std::mem::take(&mut lock(&self.told.0))
        }
        fn model<T>(&self, f: impl FnOnce(&mut Model) -> T) -> T {
            f(&mut lock(&self.page.shared.model))
        }
    }

    #[test]
    fn files_are_chosen_with_the_pointer_like_anywhere_in_windows() {
        let mut d = Desk::new(Module::new(12).topic());
        d.click("File 11,", NONE);
        d.click("File 9,", CTRL);
        assert_eq!(d.chosen(), [11, 9]);
        d.click("File 7,", SHIFT);
        assert_eq!(d.chosen(), [9, 8, 7]);
        d.click("File 8,", CTRL);
        assert_eq!((d.chosen(), d.has("2 chosen"), d.has("Show in folder")), (vec![9, 7], true, false));
        d.click("Copy", NONE);
        d.click("File 5,", NONE);
        d.click("Copy", NONE);
        d.click("Show in folder", NONE);
        d.click("Choose none", NONE);
        assert_eq!((d.told(), d.chosen()), (vec!["copy all 9 7".into(), "copy 5".into(), "show 5".into()], vec![]));
        // Twice in quick succession.
        d.click("File 5,", NONE);
        d.click("File 5,", NONE);
        assert!(d.has("Back") && d.has("Draw"));
    }
    #[test]
    fn everything_can_be_done_with_the_keyboard() {
        let mut d = Desk::new(Module::new(12).topic());
        d.press(Key::Tab, NONE);
        d.press(Key::Tab, NONE);
        assert_eq!(d.focus(), "File 12, picture");
        d.press(Key::Right, NONE);
        d.press(Key::Right, SHIFT);
        d.press(Key::Right, SHIFT);
        assert_eq!(d.chosen(), [11, 10, 9]);
        d.press(Key::Left, SHIFT);
        assert_eq!(d.chosen(), [11, 10], "goes back on itself");
        d.press(Key::Space, NONE);
        assert_eq!(d.chosen(), [11]);
        d.press(Key::Char('a'), CTRL);
        assert_eq!(d.chosen().len(), 12);
        d.press(Key::Escape, NONE);
        assert_eq!(d.chosen().len(), 0);
        // Without a choice it is the one with the focus.
        d.press(Key::Char('c'), CTRL);
        assert_eq!(d.told(), ["copy 10"]);
        d.press(Key::Enter, NONE);
        assert!(d.has("Back"));
        d.press(Key::Right, NONE);
        d.press(Key::Char('c'), CTRL);
        assert_eq!(d.told(), ["copy 9"]);
        d.press(Key::Escape, NONE);
        assert_eq!(d.focus(), "File 9, picture", "back where one has got to");
        // Letters go into the search.
        d.press(Key::Char('1'), NONE);
        d.press(Key::Char('2'), NONE);
        assert_eq!((d.focus(), d.page.shown.rows.len()), ("Search".into(), 1));
        d.press(Key::Enter, NONE);
        assert_eq!(d.focus(), "File 12, picture");
        d.press(Key::Escape, NONE);
        assert_eq!(d.page.shown.rows.len(), 12);
    }
    #[test]
    fn deleting_asks_first_and_the_next_one_takes_its_place() {
        let mut d = Desk::new(Module::new(5).topic());
        d.click("File 4,", NONE);
        d.press(Key::Delete, NONE);
        assert!(d.has("Delete this picture for good?"));
        d.press(Key::Escape, NONE);
        assert!(!d.has("Delete this picture") && d.told().is_empty());
        d.click("File 3,", CTRL);
        d.press(Key::Delete, NONE);
        assert!(d.has("Delete 2 pictures for good?"));
        // By the keyboard one gets to the button that does nothing first.
        d.press(Key::Tab, NONE);
        assert_eq!(d.focus(), "Cancel");
        d.press(Key::Tab, NONE);
        d.press(Key::Enter, NONE);
        assert_eq!(d.told(), ["delete 4 3"]);
        // It failed: they are still there, and it is said.
        d.model(|m| m.trouble = Some("2 of 2 not deleted: No.".into()));
        d.pass();
        assert!(d.has("2 of 2 not deleted") && d.has("File 4,"));
        // A large one that goes makes room for the next, and the last one for the one before.
        d.press(Key::Escape, NONE);
        d.page.enlarge(crate::model::key("capture", 2));
        d.model(|m| m.gone(crate::model::key("capture", 2)));
        d.pass();
        assert!(d.has("File 1,") && d.has("Back"));
        d.model(|m| m.gone(crate::model::key("capture", 1)));
        d.pass();
        assert!(d.has("File 3,") && d.has("Back"));
        d.model(|m| m.latest("capture", Files::default()));
        d.pass();
        assert!(d.has("No pictures or videos yet") && !d.has("Back"));
    }
    #[test]
    fn a_picture_is_handed_to_whoever_draws_and_a_video_is_played() {
        let video = File { kind: FileKind::Video, seconds: Some(83.0), ..file(2, 2000) };
        let mut d = Desk::new(Files { files: vec![video, file(1, 1000)], count: Some(2) });
        d.page.enlarge(crate::model::key("capture", 1));
        d.pass();
        d.click("Draw", NONE);
        d.press(Key::Left, NONE);
        assert!(!d.has("Draw"), "not on a video");
        d.click("Play", NONE);
        assert_eq!(d.told(), ["draw with capture 1", "play 2"]);
        // Without anybody who draws there is no such button.
        d.press(Key::Right, NONE);
        d.model(|m| m.module("capture", Can::default()));
        d.pass();
        assert!(!d.has("Draw") && !d.has("Delete") && d.has("Copy"));
    }
    #[test]
    fn one_or_several_are_sent_to_the_phone_while_it_is_there() {
        let mut d = Desk::new(Module::new(201).topic());
        d.click("File 201,", NONE);
        assert!(d.has("Show in folder") && !d.has("Send to phone"), "nobody is there");
        d.told.1.store(true, Relaxed);
        d.pass();
        d.click("Send to phone", NONE);
        d.click("File 200,", CTRL);
        d.click("Send to phone", NONE);
        // Large, and in the menu.
        d.press(Key::Escape, NONE);
        d.page.enlarge(crate::model::key("capture", 199));
        d.pass();
        d.click("Send to phone", NONE);
        d.press(Key::Escape, NONE);
        let s = d.rec.spots.iter().find(|s| s.name.starts_with("File 198,")).unwrap();
        let r = d.rec.place(s, &d.st);
        let s = d.st.context(&d.rec, r.cx(), r.cy());
        d.after(s);
        let lines: Vec<_> = d.rec.spots.iter().filter(|s| s.role == Role::MenuLine).map(|s| s.name.as_str()).collect();
        assert_eq!(lines, ["Open", "Draw", "Copy", "Show in folder", "Send to phone", "Delete"]);
        d.click("Send to phone", NONE);
        assert_eq!(d.told(), ["to phone 201", "to phone 201 200", "to phone 199", "to phone 198"]);
        // More than it takes at once.
        d.press(Key::Char('a'), CTRL);
        assert!(d.has("200 chosen") && d.has("Send to phone"));
        let ask = d.model(Model::asks).remove(0);
        d.model(|m| m.page(&ask, Module::new(MOST as u64 + 1).page(&ask)));
        d.pass();
        d.press(Key::Char('a'), CTRL);
        assert!(d.has("201 chosen") && !d.has("Send to phone"));
    }
    #[test]
    fn chosen_files_are_pulled_out_together() {
        let mut d = Desk::new(Module::new(6).topic());
        d.click("File 6,", NONE);
        d.click("File 5,", CTRL);
        let pull = |d: &mut Desk, name: &str| {
            let s = d.rec.spots.iter().find(|s| s.name.starts_with(name)).unwrap();
            let r = d.rec.place(s, &d.st);
            d.st.pointer_down(&d.rec, r.cx(), r.cy(), NONE);
            let step = d.st.pointer_move(&d.rec, r.cx() + 30.0, r.cy());
            d.after(step);
        };
        pull(&mut d, "File 5,");
        pull(&mut d, "File 3,");
        assert_eq!((d.told(), d.chosen()), (vec!["drag 6 5".into(), "drag 3".into()], vec![3]));
    }
    #[test]
    fn among_ten_thousand_only_pictures_near_the_view_are_wanted() {
        let all = Module::new(10_000);
        let mut d = Desk::new(all.topic());
        loop {
            let asks = d.model(Model::asks);
            if asks.is_empty() {
                break;
            }
            asks.iter().for_each(|a| d.model(|m| m.page(a, all.page(a))));
        }
        let start = Instant::now();
        d.pass();
        assert_eq!(d.page.shown.rows.len(), 10_000);
        let ids = |d: &Desk| {
            let mut v: Vec<u64> = d.page.wanted.iter().map(|w| d.page.shown.rows[d.page.place(w.key).unwrap()].file.id).collect();
            v.sort();
            v
        };
        let near = ids(&d);
        assert!(near.len() < 60 && near.last() == Some(&10_000), "{near:?}");
        d.st.scroll_to(GRID, 200_000.0);
        d.pass();
        let far = ids(&d);
        assert!(far.len() < 60 && far.last() < Some(&9000), "{far:?}");
        // The first of them is in the middle of what is painted.
        let first = d.page.place(d.page.wanted[0].key).unwrap();
        let y = d.page.shown.cells.as_ref().unwrap().1.place(first).cy() - d.st.scroll(GRID.into());
        assert!((-100.0..700.0).contains(&y), "{y}");
        assert!(start.elapsed() < Duration::from_secs(3));
    }
    #[test]
    fn a_file_from_the_bar_opens_large_once_it_is_known() {
        let mut d = Desk::new(Module::new(3).topic());
        *lock(&d.page.shared.want) = Some(crate::model::key("capture", 4));
        d.pass();
        assert!(!d.has("Back"));
        d.model(|m| m.latest("capture", Module::new(4).topic()));
        d.pass();
        assert!(d.has("Back") && d.has("File 4,"));
    }
}
