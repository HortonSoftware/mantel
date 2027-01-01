//! The window: all sets, and one of them being made or changed. Nothing of a set counts until it is saved.
use crate::art::{map, within, Map};
use crate::clock::said;
use crate::geom::Screen;
use crate::lock;
use crate::matching::found;
use crate::set::*;
use crate::work::{as_now, why_not, Work};
use mantel_kit::shapes::{rect, Rect};
use mantel_kit::window::{App, Handle};
use mantel_kit::{Act, Button, Corner, Field, Fill, Height, Id, Ink, Key, Level, Line, Mods, Row, Space, State as Kept, Tone, Type, Ui, Value};
use std::sync::{Arc, Mutex};

pub const SIZE: (f32, f32) = (560.0, 660.0);
pub const LEAST: (f32, f32) = (440.0, 360.0);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    Open(u64),
    Stop,
    Before,
    Edit(u64),
    /// Asks first.
    Delete(u64),
    Sure(u64),
    New,
    // While one is being changed.
    Name,
    Shortcut,
    Belongs(usize),
    Remove(usize),
    Sort,
    Path,
    Args,
    Browse,
    Add,
    Now,
    Save,
    Back,
}

/// What comes from another thread, because it takes a moment.
pub enum Came {
    /// What is open now and not in the set with this id.
    Windows(u64, Vec<Screen>, Vec<Item>),
    Picked(String),
}
pub type Slot = Arc<Mutex<Vec<Came>>>;

/// What can be added by hand.
const SORTS: [&str; 5] = ["Folder", "File", "Page", "Program", "Project"];
const PAGE: usize = 2;
const PROGRAM: usize = 3;

pub struct Draft {
    set: Set,
    name: Line,
    /// Whether each belongs to the set. Those that did come first.
    on: Vec<bool>,
    /// How many were in the set before.
    old: usize,
    screens: Vec<Screen>,
    loading: bool,
    sort: usize,
    path: Line,
    args: Line,
    /// Something other than the name is different.
    touched: bool,
    /// The places are those of now, and not of when it was saved.
    now: bool,
}
impl Draft {
    fn changed(&self) -> bool {
        self.touched || self.name.text() != self.set.name || !self.path.text().trim().is_empty()
    }
}

pub struct Page {
    work: Arc<Work>,
    pub draft: Option<Draft>,
    /// The one that is about to be deleted.
    sure: Option<u64>,
    pub trouble: Option<String>,
    /// What Core says about the keys.
    pub keys: Arc<Mutex<[Option<String>; KEYS as usize]>>,
    pub slot: Slot,
    /// Fetches what is open and not in this set, into the slot.
    pub fetch: Box<dyn Fn(Set)>,
    /// Lets the person pick a folder, or else a file, into the slot.
    pub pick: Box<dyn Fn(bool, isize)>,
    pub closed: Box<dyn Fn()>,
}

fn last(path: &str) -> String {
    path.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or(path).to_string()
}
fn by_hand(name: String, what: What) -> Item {
    Item { name, what, program: Program::default(), class: String::new(), title: String::new(), place: None, hand: true, lofty: false, tile: None }
}
/// What stands below its name.
fn detail(i: &Item) -> String {
    if let Some(why) = why_not(i) {
        return why.into();
    }
    match &i.what {
        What::Folder { path } | What::File { path } => path.clone(),
        What::Web { address } => address.clone(),
        What::Program { path, args, folder } if i.hand => args.last().or(folder.as_ref()).unwrap_or(path).clone(),
        _ => i.title.clone(),
    }
}
fn glyph(i: &Item) -> &'static str {
    match &i.what {
        What::Folder { .. } => "folder",
        What::File { .. } => "file",
        What::Web { .. } => "globe",
        _ => "window",
    }
}

/// The screens and windows within `r`. `chosen`: whether a window belongs to it.
pub fn draw_map(ui: &mut Ui<Do>, id: Id, r: Rect, m: &Map, name: &str, chosen: &dyn Fn(usize) -> bool) {
    let r = m.fit(r);
    let small = r.w < 200.0;
    let (gap, radius) = if small { (1.0, 3.0) } else { (2.0, 6.0) };
    let radius = ui.t.round(radius);
    let (screen, edge) = (ui.t.fill(Fill::Track), ui.t.ink(Ink::Faint));
    let (accent, solid) = (ui.t.fill(Fill::Accent), ui.t.palette.solid);
    ui.paint(|p| {
        for s in &m.screens {
            let s = within(r, s, gap);
            p.fill(s, radius, screen);
            p.stroke(s, radius, 1.0, edge.alpha(edge.a * 0.6));
        }
        for (_, a) in m.windows.iter().filter(|w| chosen(w.0)) {
            let a = within(r, a, gap + 1.5);
            p.fill(a, radius * 0.7, solid.alpha(1.0));
            p.fill(a, radius * 0.7, accent.alpha(0.85));
            p.stroke(a, radius * 0.7, 1.0, solid.alpha(0.9));
        }
    });
    ui.picture(id, r, name);
}

impl Page {
    pub fn new(work: Arc<Work>) -> Page {
        Page { work, draft: None, sure: None, trouble: None, keys: Arc::default(), slot: Slot::default(), fetch: Box::new(|_| {}), pick: Box::new(|_, _| {}), closed: Box::new(|| {}) }
    }
    /// A new one, or the one with this id.
    pub fn edit(&mut self, id: Option<u64>) {
        let set = match id {
            Some(id) => match self.work.look(|s| s.get(id).cloned()) {
                Some(s) => s,
                None => return self.trouble = Some(crate::store::GONE.into()),
            },
            None => Set { key: self.work.look(|s| s.free_key()), ..Set::default() },
        };
        (self.fetch)(set.clone());
        self.trouble = None;
        self.draft = Some(Draft {
            name: Line::new(&set.name),
            on: vec![true; set.items.len()],
            old: set.items.len(),
            screens: set.screens.clone(),
            set,
            loading: true,
            sort: 0,
            path: Line::default(),
            args: Line::default(),
            touched: false,
            now: id.is_none(),
        });
    }
    fn came(&mut self) {
        for c in std::mem::take(&mut *lock(&self.slot)) {
            let Some(d) = &mut self.draft else { continue };
            match c {
                // It may be for one that has been left since.
                Came::Windows(id, screens, items) if id == d.set.id && d.loading => {
                    let new = d.set.id == 0;
                    if new {
                        d.set.screens = screens.clone();
                    }
                    d.on.extend(items.iter().map(|_| new));
                    d.set.items.extend(items);
                    (d.screens, d.loading) = (screens, false);
                }
                Came::Windows(..) => {}
                Came::Picked(p) => d.path = Line::new(&p),
            }
        }
    }

    pub fn draw(&mut self, ui: &mut Ui<Do>, area: Rect) {
        self.came();
        let t = *ui.t;
        let edge = t.space(Space::Edge);
        let mut a = rect(area.x + edge, area.y, area.w - 2.0 * edge, area.h - edge);
        let mut foot = a.cut_bottom(t.height(Height::Control));
        a.cut_bottom(t.space(Space::Gap));
        if let Some(text) = &self.trouble {
            let pad = t.space(Space::Gap);
            let high = ui.lines(text, Type::Body, a.w - 3.0 * pad - t.glyph()).max(t.line(Type::Body)) + 2.0 * pad - 4.0;
            ui.note(&mut a.cut_bottom(high), Tone::Bad, text);
            a.cut_bottom(pad);
        }
        match &self.draft {
            None => self.all(ui, a, &mut foot),
            Some(d) => self.one(ui, a, &mut foot, d),
        }
    }

    fn all(&self, ui: &mut Ui<Do>, a: Rect, foot: &mut Rect) {
        let t = *ui.t;
        let b = Button::primary("New").glyph("plus");
        ui.button("new", foot.cut_right(ui.button_width(&b)), b, Do::New);
        let (sets, before) = self.work.look(|s| (s.sets().to_vec(), s.before().cloned()));
        if sets.is_empty() && before.is_none() {
            return ui.text_as(a, "No workspaces yet", Type::Body, Ink::Dim, mantel_kit::compose::Align::Center);
        }
        let (gap, tight, one) = (t.space(Space::Gap), t.space(Space::Tight), t.height(Height::Control));
        let (going, keys, w) = (self.work.going(), lock(&self.keys).clone(), a.w);
        let high = ui.row_height(true).max(64.0) + 2.0 * tight;
        ui.scroll("all", rect(a.x, a.y, a.w + t.space(Space::Edge) - 2.0, a.h), |ui| {
            let mut a = rect(0.0, 0.0, w, 1e6);
            let mut line = |ui: &mut Ui<Do>, set: &Set, name: &str, words: &str, act: Do| {
                let id = Id::from("set").with(set.id);
                let r = a.cut_top(high);
                a.cut_top(tight);
                ui.surface(r, Corner::Card, Fill::Card);
                let mut r = r.inset(tight, tight);
                draw_map(ui, id.with(9), r.cut_left(124.0), &map(set), "Arrangement", &|_| true);
                r.cut_left(gap);
                let (now, sure) = (going.as_ref().is_some_and(|g| g.id == set.id), self.sure == Some(set.id));
                let b = if now { Button::new("Stop").glyph("stop") } else { Button::danger("Delete") };
                let end = match (now || sure, set.id) {
                    (true, _) => ui.button_width(&b),
                    (_, 0) => 0.0,
                    _ => 2.0 * one,
                };
                let what = Row { title: name, detail: words, end, ..Row::default() };
                ui.row(id, r, what, Some(act), |ui, e| {
                    let mut e = rect(e.x, e.cy() - one / 2.0, e.w, one);
                    if now {
                        ui.button(id.with(1), e, b, Do::Stop);
                    } else if sure {
                        ui.button(id.with(2), e, b, Do::Sure(set.id));
                    } else {
                        ui.icon_button(id.with(3), e.cut_left(one), "edit", &format!("Change {name}"), false, Do::Edit(set.id));
                        ui.icon_button(id.with(4), e, "trash", &format!("Delete {name}"), false, Do::Delete(set.id));
                    }
                });
            };
            for s in &sets {
                let key = s.key.and_then(|k| keys[(k as usize - 1).min(keys.len() - 1)].clone());
                let words = key.map_or_else(|| s.words(), |k| format!("{} \u{b7} {k}", s.words()));
                line(ui, s, &s.name, &words, Do::Open(s.id));
            }
            if let Some(b) = &before {
                let (day, time) = said(b.time, ui.now);
                line(ui, &b.set, day, &format!("{} \u{b7} {time}", b.set.words()), Do::Before);
            }
            a.y
        });
    }

    fn one(&self, ui: &mut Ui<Do>, mut a: Rect, foot: &mut Rect, d: &Draft) {
        let t = *ui.t;
        let (gap, tight, hair, field, one) = (t.space(Space::Gap), t.space(Space::Tight), t.space(Space::Hair), t.height(Height::Field), t.height(Height::Control));
        let b = Button::primary("Save").disabled(d.name.text().trim().is_empty() || !d.on.contains(&true));
        ui.button("save", foot.cut_right(ui.button_width(&b)), b, Do::Save);
        foot.cut_right(tight);
        let b = Button::new("Cancel");
        ui.button("back", foot.cut_right(ui.button_width(&b)), b, Do::Back);
        if d.set.id != 0 {
            let b = Button::new("Use places of now").disabled(d.loading);
            ui.button("now", foot.cut_left(ui.button_width(&b)), b, Do::Now);
        }

        write(ui, "name", a.cut_top(field), "Name", "Name, such as Work", &d.name, Do::Name);
        a.cut_top(gap);
        let m = map(&d.set);
        let high = (a.w / m.ratio.max(1.0)).min(150.0).min(a.h * 0.32);
        draw_map(ui, "map".into(), a.cut_top(high), &m, "Arrangement", &|i| d.on[i]);
        a.cut_top(gap);

        let (w, tall) = (a.w, ui.row_height(true));
        let keys = lock(&self.keys).clone();
        ui.scroll("one", rect(a.x, a.y, a.w + t.space(Space::Edge) - 2.0, a.h), |ui| {
            let mut a = rect(0.0, 0.0, w, 1e6);
            let choice = t.height(Height::Choice);
            let rows = |hand: bool| d.set.items.iter().enumerate().filter(move |(_, i)| i.hand == hand);

            let n = rows(false).count();
            if d.loading || n > 0 {
                let mut c = ui.section(&mut a, "Windows", if n > 0 { n as f32 * (tall + 2.0) - 2.0 } else { 22.0 });
                if n == 0 {
                    ui.progress("loading", c, "Looking at the windows", Level::Busy);
                }
                for (i, item) in rows(false) {
                    let (r, id) = (c.cut_top(tall), Id::from("window").with(i as u64));
                    c.cut_top(2.0);
                    let words = detail(item);
                    let what = Row { title: &item.name, detail: &words, glyph: Some(glyph(item).into()), end: ui.switch_size().0 + tight, ..Row::default() };
                    ui.row(id, r, what, Some(Do::Belongs(i)), |ui, e| {
                        ui.switch(id.with(1), rect(e.x, e.y, e.w - tight, e.h), &item.name, d.on[i], false, Do::Belongs(i));
                    });
                }
            }

            let n = rows(true).count() as f32;
            let program = d.sort == PROGRAM;
            let high = n * (tall + 2.0) + choice + gap + field + if program { gap + field } else { 0.0 } + 2.0 * hair;
            let mut c = ui.section(&mut a, "Also open", high);
            for (i, item) in rows(true) {
                let (r, id) = (c.cut_top(tall), Id::from("extra").with(i as u64));
                c.cut_top(2.0);
                let words = detail(item);
                let what = Row { title: &item.name, detail: &words, glyph: Some(glyph(item).into()), end: one, ..Row::default() };
                ui.row(id, r, what, None, |ui, e| {
                    let (x, y) = e.center_point();
                    ui.icon_button(id.with(1), rect(x - one / 2.0, y - one / 2.0, one, one), "close", &format!("Remove {}", item.name), false, Do::Remove(i));
                });
            }
            let mut c = c.inset(hair, hair);
            ui.choice("sort", c.cut_top(choice), "What", &SORTS, d.sort, Do::Sort);
            c.cut_top(gap);
            let mut line = c.cut_top(field);
            let b = Button::new("Add").disabled(d.path.text().trim().is_empty());
            let r = line.cut_right(ui.button_width(&b));
            ui.button("add", rect(r.x, r.cy() - one / 2.0, r.w, one), b, Do::Add);
            line.cut_right(tight);
            if d.sort != PAGE {
                let b = Button::new("Browse");
                let r = line.cut_right(ui.button_width(&b));
                ui.button("browse", rect(r.x, r.cy() - one / 2.0, r.w, one), b, Do::Browse);
                line.cut_right(tight);
            }
            write(ui, "path", line, SORTS[d.sort], if d.sort == PAGE { "example.com" } else { "" }, &d.path, Do::Path);
            if program {
                c.cut_top(gap);
                write(ui, "args", c.cut_top(field), "Arguments", "", &d.args, Do::Args);
            }

            let mut c = ui.section(&mut a, "Shortcut", choice + 2.0 * hair).inset(hair, hair);
            let labels: Vec<String> = std::iter::once("None".into()).chain((1..=KEYS).map(|k| k.to_string())).collect();
            if let Some(k) = d.set.key.and_then(|k| keys[(k as usize - 1).min(keys.len() - 1)].as_ref()) {
                let r = c.cut_right(ui.width(k, Type::Caption) + tight);
                ui.text(rect(r.x + tight, r.y, r.w - tight, r.h), k, Type::Caption, Ink::Dim);
                c.cut_right(tight);
            }
            ui.choice("key", c, "Shortcut", &labels.iter().map(String::as_str).collect::<Vec<_>>(), d.set.key.unwrap_or(0) as usize, Do::Shortcut);
            a.y - t.space(Space::Edge) + 2.0
        });
    }

    fn line(&mut self, d: Do) -> Option<&mut Line> {
        let draft = self.draft.as_mut()?;
        match d {
            Do::Name => Some(&mut draft.name),
            Do::Path => Some(&mut draft.path),
            Do::Args => Some(&mut draft.args),
            _ => None,
        }
    }

    pub fn done(&mut self, act: Do, value: Option<Value>, window: Handle) {
        self.trouble = None;
        if !matches!(act, Do::Delete(_)) {
            self.sure = None;
        }
        let w = self.work.clone();
        let r = match act {
            Do::Open(id) => w.open(id),
            Do::Before => w.open_before(),
            Do::Stop => {
                w.stop();
                Ok(())
            }
            // The bar can ask for another one while this one is being written.
            Do::New | Do::Edit(_) if self.draft.as_ref().is_some_and(Draft::changed) => {
                let id = if let Do::Edit(id) = act { id } else { 0 };
                if self.draft.as_ref().is_some_and(|d| d.set.id == id) {
                    Ok(())
                } else {
                    Err("Save or cancel this one first.".into())
                }
            }
            Do::New | Do::Edit(_) => {
                self.edit(if let Do::Edit(id) = act { Some(id) } else { None });
                return;
            }
            Do::Delete(id) => {
                self.sure = Some(id);
                Ok(())
            }
            Do::Sure(id) => w.delete(id),
            Do::Name | Do::Path | Do::Args => {
                match (self.line(act), value) {
                    (Some(l), Some(Value::Letter(at, mark))) => l.go(at, mark),
                    (Some(l), Some(Value::Text(text))) => *l = Line::new(&text),
                    _ => {}
                }
                Ok(())
            }
            Do::Back => {
                self.draft = None;
                Ok(())
            }
            Do::Save => self.save(),
            Do::Add => self.add(),
            Do::Browse => {
                let folder = self.draft.as_ref().is_some_and(|d| !matches!(d.sort, 1 | PROGRAM));
                (self.pick)(folder, window.hwnd().0 as isize);
                Ok(())
            }
            Do::Belongs(_) | Do::Remove(_) | Do::Sort | Do::Now | Do::Shortcut => {
                let Some(d) = &mut self.draft else { return };
                d.touched |= act != Do::Sort;
                match (act, value) {
                    (Do::Belongs(i), v) if i < d.on.len() => d.on[i] = if let Some(Value::On(on)) = v { on } else { !d.on[i] },
                    (Do::Remove(i), _) if i < d.on.len() => {
                        d.set.items.remove(i);
                        d.on.remove(i);
                        d.old -= (i < d.old) as usize;
                    }
                    (Do::Sort, Some(Value::Pick(i))) if i != d.sort => (d.sort, d.path, d.args) = (i.min(SORTS.len() - 1), Line::default(), Line::default()),
                    (Do::Shortcut, Some(Value::Pick(i))) => d.set.key = (i > 0).then_some(i.min(KEYS as usize) as u8),
                    (Do::Now, _) => {
                        // Those that are only offered are where they are now anyway.
                        let new = d.set.items.split_off(d.old);
                        d.set = as_now(std::mem::take(&mut d.set), w.world.screens(), &w.world.windows());
                        d.set.items.extend(new);
                        d.screens = d.set.screens.clone();
                        d.now = true;
                    }
                    _ => {}
                }
                Ok(())
            }
        };
        self.trouble = r.err();
    }

    fn save(&mut self) -> Result<(), String> {
        let Some(d) = &self.draft else { return Ok(()) };
        let mut set = d.set.clone();
        set.name = d.name.text();
        let new = set.items.split_off(d.old.min(set.items.len()));
        let mut added = new.into_iter().zip(&d.on[d.old.min(d.on.len())..]).filter(|(_, on)| **on).map(|(i, _)| i).peekable();
        // The places of what has come are those on the screens of now, so the others have to be so too.
        if set.id != 0 && set.screens != d.screens && added.peek().is_some_and(|i| i.place.is_some()) {
            set = as_now(set, d.screens.clone(), &[]);
        }
        let mut on = d.on.iter();
        set.items.retain(|_| *on.next().unwrap_or(&true));
        set.items.extend(added.map(|i| Item { tile: i.tile.filter(|_| d.now), ..i }));
        if d.now {
            set.tiles = self.work.tiles(&set.screens);
        }
        self.work.save(set)?;
        self.draft = None;
        Ok(())
    }

    fn add(&mut self) -> Result<(), String> {
        let editor = self.work.settings().editor;
        let world = self.work.world.clone();
        let Some(d) = &mut self.draft else { return Ok(()) };
        let text = d.path.text();
        let path = text.trim().trim_matches('"').to_string();
        let there = |folder: bool| {
            let p = std::path::Path::new(&path);
            if is_path(&path) && if folder { p.is_dir() } else { p.is_file() } {
                Ok(())
            } else {
                Err(if folder { "There is no such folder." } else { "There is no such file." }.to_string())
            }
        };
        let new = match d.sort {
            0 => {
                there(true)?;
                vec![by_hand(last(&path), What::Folder { path: path.clone() })]
            }
            1 => {
                there(false)?;
                vec![by_hand(last(&path), What::File { path: path.clone() })]
            }
            PAGE => {
                let a = address(&path).ok_or("This is not the address of a page.")?;
                let host = a.split("//").nth(1).and_then(|r| r.split(['/', '?', '#']).next()).unwrap_or(&a).to_string();
                vec![by_hand(host, What::Web { address: a })]
            }
            PROGRAM => {
                there(false)?;
                if !path.to_lowercase().ends_with(".exe") {
                    return Err("A program ends with .exe. Add anything else as a file.".into());
                }
                // The first word of a line is taken for the program, and by other rules.
                let args = crate::desk::split(&format!("x {}", d.args.text())).split_off(1);
                vec![by_hand(crate::desk::name_of(&path), What::Program { path: path.clone(), args, folder: None })]
            }
            _ => {
                there(true)?;
                let one = |(name, what)| by_hand(format!("{} \u{b7} {name}", last(&path)), what);
                world.project(&path, &editor).into_iter().map(one).collect()
            }
        };
        d.on.extend(new.iter().map(|_| true));
        d.set.items.extend(new);
        d.touched = true;
        (d.path, d.args) = (Line::default(), Line::default());
        Ok(())
    }
}

fn write(ui: &mut Ui<Do>, id: &str, r: Rect, label: &str, hint: &str, line: &Line, action: Do) {
    let text = line.text();
    ui.field(id, r, Field { label, hint, text: &text, caret: line.caret(), select: Some(line.marked()), ..Field::default() }, action);
}

/// What is open and has no part in the set.
pub fn others(work: &Work, set: &Set) -> (Vec<Screen>, Vec<Item>) {
    let (screens, seen) = (work.world.screens(), work.world.windows());
    let used = found(set, &screens, &seen);
    let rest: Vec<_> = seen.into_iter().enumerate().filter(|(j, _)| !used.iter().any(|u| u.1 == *j)).map(|(_, s)| s).collect();
    let items = crate::work::items_of(&rest, work.world.starts(&rest), &screens);
    (screens, items)
}

impl App for Page {
    type Action = Do;
    fn view(&mut self, ui: &mut Ui<Do>, area: Rect) {
        self.draw(ui, area);
    }
    fn act(&mut self, act: Act<Do>, st: &mut Kept, window: Handle) {
        let was = self.draft.is_some();
        self.done(act.action, act.value, window);
        if !was && self.draft.as_ref().is_some_and(|d| d.set.id == 0) {
            st.set_focus("name", false);
        }
    }
    fn key(&mut self, key: Key, m: Mods, st: &mut Kept, window: Handle) -> bool {
        if key == Key::Escape && self.draft.is_some() {
            self.done(Do::Back, None, window);
            return true;
        }
        let Some(d) = [("name", Do::Name), ("path", Do::Path), ("args", Do::Args)].into_iter().find(|f| st.focus() == Some(f.0.into())).map(|f| f.1) else { return false };
        match key {
            Key::Enter => self.done(if d == Do::Name { Do::Save } else { Do::Add }, None, window),
            Key::Char('v') if m.ctrl => {
                let Some(text) = window.copied() else { return false };
                self.line(d).into_iter().for_each(|l| l.insert(text.trim()));
            }
            _ => return self.line(d).is_some_and(|l| l.key(key, m)),
        }
        true
    }
    fn closed(&mut self) {
        (self.closed)();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::area;
    use crate::matching::tests::seen;
    use crate::matching::Seen;
    use crate::store::tests::Folder;
    use crate::work::tests::made;

    fn page(f: &Folder) -> (Page, Arc<crate::work::tests::Made>) {
        let (w, m) = made(f);
        let mut p = Page::new(w.clone());
        let slot = p.slot.clone();
        p.fetch = Box::new(move |set| {
            let (s, i) = others(&w, &set);
            lock(&slot).push(Came::Windows(set.id, s, i));
        });
        (p, m)
    }
    fn does(p: &mut Page, d: Do, v: Option<Value>) {
        p.came();
        p.done(d, v, Handle::default());
        p.came();
    }
    fn text(s: &str) -> Option<Value> {
        Some(Value::Text(s.into()))
    }
    fn saved(p: &Page) -> Vec<Set> {
        p.work.look(|s| s.sets().to_vec())
    }

    #[test]
    fn one_is_made_from_what_is_open() {
        let f = Folder::new();
        let (mut p, _) = page(&f);
        does(&mut p, Do::New, None);
        does(&mut p, Do::Save, None);
        assert!(p.trouble.is_some() && saved(&p).is_empty(), "without a name");
        does(&mut p, Do::Name, text("Work"));
        does(&mut p, Do::Belongs(1), Some(Value::On(false)));
        does(&mut p, Do::Save, None);
        let s = &saved(&p)[0];
        assert_eq!((s.name.as_str(), s.key, s.items.len(), s.items[0].name.as_str()), ("Work", Some(1), 1, "write"));
        assert!(p.draft.is_none());
    }
    #[test]
    fn one_is_changed_and_nothing_counts_before_it_is_saved() {
        let f = Folder::new();
        let (mut p, m) = page(&f);
        let id = p.work.make("Work").unwrap();
        lock(&m.windows).push(Seen { area: area(2600, 100, 500, 500), ..seen(3, "new.exe", "New") });
        does(&mut p, Do::Edit(id), None);
        let d = p.draft.as_ref().unwrap();
        assert_eq!((d.on.clone(), d.old), (vec![true, true, false], 2), "what is new is only offered");
        does(&mut p, Do::Belongs(2), None);
        does(&mut p, Do::Belongs(0), None);
        does(&mut p, Do::Shortcut, Some(Value::Pick(0)));
        does(&mut p, Do::Back, None);
        assert_eq!((saved(&p)[0].items.len(), saved(&p)[0].key), (2, Some(1)));
        does(&mut p, Do::Edit(id), None);
        does(&mut p, Do::Belongs(2), None);
        does(&mut p, Do::Belongs(0), None);
        does(&mut p, Do::Shortcut, Some(Value::Pick(3)));
        lock(&m.windows)[1].area.x += 50;
        does(&mut p, Do::Now, None);
        does(&mut p, Do::Save, None);
        let s = saved(&p).remove(0);
        assert_eq!((s.items.iter().map(|i| i.name.clone()).collect::<Vec<_>>(), s.key), (vec!["mail".to_string(), "new".into()], Some(3)));
        assert_eq!((s.items[0].place.unwrap().area.x, s.items[1].place.unwrap().screen), (-1850, 2));
    }
    #[test]
    fn what_is_being_written_is_not_lost_to_another_one() {
        let f = Folder::new();
        let (mut p, _) = page(&f);
        let id = p.work.make("Work").unwrap();
        does(&mut p, Do::New, None);
        does(&mut p, Do::Edit(id), None);
        assert_eq!(p.draft.as_ref().unwrap().set.id, id, "nothing had been written yet");
        does(&mut p, Do::Belongs(1), None);
        does(&mut p, Do::New, None);
        let d = p.draft.as_ref().unwrap();
        assert!(d.set.id == id && !d.on[1] && p.trouble.is_some());
        does(&mut p, Do::Edit(id), None);
        assert!(!p.draft.as_ref().unwrap().on[1] && p.trouble.is_none());
    }
    #[test]
    fn it_asks_before_it_deletes() {
        let f = Folder::new();
        let (mut p, _) = page(&f);
        let id = p.work.make("Work").unwrap();
        does(&mut p, Do::Delete(id), None);
        does(&mut p, Do::Stop, None);
        assert!(p.sure.is_none() && saved(&p).len() == 1);
        does(&mut p, Do::Delete(id), None);
        does(&mut p, Do::Sure(id), None);
        assert!(saved(&p).is_empty());
    }
    #[test]
    fn things_are_added_by_hand() {
        let f = Folder::new();
        let (mut p, _) = page(&f);
        std::fs::create_dir_all(f.0.join("Harbour")).unwrap();
        let folder = f.0.join("Harbour").to_string_lossy().into_owned();
        let me = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        does(&mut p, Do::New, None);
        let mut add = |sort: usize, path: &str, args: &str| {
            does(&mut p, Do::Sort, Some(Value::Pick(sort)));
            does(&mut p, Do::Path, text(path));
            does(&mut p, Do::Args, text(args));
            does(&mut p, Do::Add, None);
            let d = p.draft.as_ref().unwrap();
            p.trouble.is_none().then(|| d.set.items.last().unwrap().clone())
        };
        assert_eq!(add(0, &format!("\"{folder}\""), "").unwrap().what, What::Folder { path: folder.clone() });
        assert_eq!(add(2, "example.com/boats", "").unwrap().name, "example.com");
        assert_eq!(add(3, &me, "--one \"two words\"").unwrap().what, What::Program { path: me.clone(), args: vec!["--one".into(), "two words".into()], folder: None });
        for (line, words) in [(" --one", vec!["--one"]), ("--name=\"two words\" x", vec!["--name=two words", "x"]), ("", vec![])] {
            let What::Program { args, .. } = add(3, &me, line).unwrap().what else { panic!() };
            assert_eq!(args, words, "{line}");
        }
        assert_eq!(add(4, &folder, "").unwrap().name, "Harbour \u{b7} Editor");
        for (sort, path) in [(0, &*me), (0, r"\\there\share"), (1, &*folder), (2, "file:///c:/a"), (3, &*folder), (4, "Harbour")] {
            assert!(add(sort, path, "").is_none(), "{path}");
        }
        let n = p.draft.as_ref().unwrap().set.items.len();
        does(&mut p, Do::Remove(n - 1), None);
        does(&mut p, Do::Name, text("Code"));
        does(&mut p, Do::Save, None);
        assert_eq!(saved(&p)[0].items.iter().filter(|i| i.hand).count(), 6);
    }
}
