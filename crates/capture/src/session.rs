//! One capture from the frozen screens to the finished picture. Everything the person does comes in here and is decided without a
//! window: what is lit, what is being drawn, what can be taken back.
use crate::geom::*;
use crate::hide::{self, Style};
use crate::mark::*;
use crate::shots::Shots;
use mantel_kit::{Key, Mods};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Area,
    Window,
    Screen,
}
pub const MODES: [Mode; 3] = [Mode::Area, Mode::Window, Mode::Screen];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tool {
    /// Takes marks and the area.
    #[default]
    Cursor,
    Crop,
    Pen,
    Marker,
    Line,
    Arrow,
    Box,
    Ellipse,
    Text,
    Step,
    Hide,
}

/// What the buttons do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Mode,
    Tool(Tool),
    Color(usize),
    Level(usize),
    Style,
    Undo,
    Redo,
    Copy,
    Save,
    SaveAs,
    Pin,
    /// For a recording: with the sound of the computer, with the microphone, and start.
    System,
    Microphone,
    Record,
    /// The places are chosen.
    Places,
    Discard,
}

/// What a recording hears.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hear {
    pub system: bool,
    pub microphone: bool,
}

/// What has to happen outside.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    Copy,
    Save,
    SaveAs,
    Pin,
    Record,
    Places,
    Discard,
    /// Put the pointer there, by one pixel for an arrow key.
    Pointer(i32, i32),
    /// The colour under the pointer, as text.
    Color(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pointer {
    Cross,
    Arrow,
    Move,
    Text,
    Pull(Grip),
}

#[derive(Clone, Default)]
pub struct Doc {
    pub area: Area,
    pub marks: Vec<Rc<Mark>>,
}

/// Every state there was. Marks are shared between them, so a state costs next to nothing.
#[derive(Default)]
pub struct History {
    past: Vec<Doc>,
    now: Doc,
    future: Vec<Doc>,
    /// What the last change was, if the next one of its kind belongs to it.
    run: Option<&'static str>,
}
impl History {
    fn new(area: Area) -> Self {
        Self { now: Doc { area, marks: vec![] }, ..Self::default() }
    }
    pub fn now(&self) -> &Doc {
        &self.now
    }
    fn change(&mut self, run: Option<&'static str>, f: impl FnOnce(&mut Doc)) {
        if run.is_none() || self.run != run {
            self.past.push(self.now.clone());
        }
        self.run = run;
        self.future.clear();
        f(&mut self.now);
    }
    fn undo(&mut self) -> bool {
        self.run = None;
        self.past.pop().map(|d| self.future.push(std::mem::replace(&mut self.now, d))).is_some()
    }
    fn redo(&mut self) -> bool {
        self.run = None;
        self.future.pop().map(|d| self.past.push(std::mem::replace(&mut self.now, d))).is_some()
    }
}

/// A mark that is being drawn, written or moved.
pub struct Live {
    pub mark: Mark,
    /// The one it will take the place of.
    pub of: Option<usize>,
}

enum Drag {
    /// A new area. It counts once the pointer has moved a little.
    New {
        from: Start,
        far: bool,
    },
    Pull {
        grip: Grip,
        was: Area,
        off: (i32, i32),
    },
    Shift {
        was: Area,
        from: (i32, i32),
    },
    Draw {
        from: Point,
    },
    Mark {
        was: Mark,
        from: (i32, i32),
    },
}

/// More than anybody goes through one after the other.
pub const MOST_PLACES: usize = 50;

/// Width and height of a text in a size.
pub type Measure = Rc<dyn Fn(&str, f32) -> (f32, f32)>;

pub struct Session {
    pub shots: Shots,
    pub screens: Vec<Screen>,
    windows: Vec<Area>,
    /// What an area can lie on: all screens, or the picture that is drawn on.
    all: Area,
    measure: Measure,
    /// Something is chosen to be recorded. Then nothing is drawn on it, copied or saved.
    pub record: Option<Hear>,
    /// Places are chosen, one after the other. Each is a number on the screens, and nothing else can be drawn.
    places: bool,
    pub mode: Mode,
    pub pointer: (i32, i32),
    /// The area while it is being drawn or pulled.
    fresh: Option<Area>,
    doc: Option<History>,
    pub tool: Tool,
    /// The highlighter has a colour of its own, and then all others.
    colors: [usize; 2],
    pub level: usize,
    pub style: Style,
    drag: Option<Drag>,
    pub live: Option<Live>,
    /// The letter of the live text in front of which the caret is.
    caret: Option<usize>,
    pub selected: Option<usize>,
    /// Goes up whenever the marks that lie still are different.
    pub revision: u64,
}

impl Session {
    pub fn new(shots: Shots, windows: Vec<Area>, measure: Measure, pointer: (i32, i32)) -> Session {
        let screens = shots.screens();
        let all = desktop(&screens);
        Session::on(shots, screens, all, windows, measure, pointer)
    }
    /// To draw on a picture, which lies somewhere on an empty screen. All of it is chosen.
    pub fn upon(shots: Shots, screen: Screen, measure: Measure, pointer: (i32, i32)) -> Session {
        let all = desktop(&shots.screens());
        let mut s = Session::on(shots, vec![screen], all, vec![all], measure, pointer);
        s.choose(all);
        s
    }
    /// To choose places on all screens, beginning with those there are.
    pub fn places(shots: Shots, measure: Measure, pointer: (i32, i32), have: &[(i32, i32)]) -> Session {
        let mut s = Session::new(shots, vec![], measure, pointer);
        s.choose(s.all);
        (s.places, s.tool) = (true, Tool::Step);
        let marks = have.iter().filter(|p| s.all.contains(p.0, p.1)).take(MOST_PLACES).map(|p| Rc::new(s.new_mark(Kind::Step((p.0 as f32 + 0.5, p.1 as f32 + 0.5)), p.0, p.1))).collect();
        if let Some(d) = &mut s.doc {
            d.now.marks = marks;
        }
        s.revision += 1;
        s
    }
    fn on(shots: Shots, screens: Vec<Screen>, all: Area, windows: Vec<Area>, measure: Measure, pointer: (i32, i32)) -> Session {
        // What sticks out of the screens cannot be in a picture.
        let windows = windows.into_iter().filter_map(|w| w.common(all)).collect();
        Session {
            shots,
            screens,
            windows,
            all,
            measure,
            record: None,
            places: false,
            mode: Mode::Area,
            pointer,
            fresh: None,
            doc: None,
            tool: Tool::Cursor,
            colors: [1, 0],
            level: 1,
            style: Style::Blur,
            drag: None,
            live: None,
            caret: None,
            selected: None,
            revision: 0,
        }
    }

    // What is shown.

    pub fn choosing_places(&self) -> bool {
        self.places
    }
    /// The places in their order.
    pub fn chosen_places(&self) -> Vec<(i32, i32)> {
        let place = |m: &Rc<Mark>| if let Kind::Step(p) = m.kind { Some((p.0.floor() as i32, p.1.floor() as i32)) } else { None };
        self.marks().iter().filter_map(place).collect()
    }

    pub fn chosen(&self) -> bool {
        self.doc.is_some()
    }
    pub fn marks(&self) -> &[Rc<Mark>] {
        self.doc.as_ref().map_or(&[], |d| &d.now().marks)
    }
    /// What stays bright: the area, or what a click would take.
    pub fn lit(&self) -> Option<Area> {
        if self.fresh.is_some() {
            return self.fresh;
        }
        if let Some(d) = &self.doc {
            return Some(d.now().area);
        }
        match self.mode {
            _ if matches!(self.drag, Some(Drag::New { .. })) => None,
            Mode::Area => None,
            Mode::Window | Mode::Screen => Some(self.under()),
        }
    }
    /// What a click takes: the window under the pointer, or the screen.
    fn under(&self) -> Area {
        let (x, y) = self.pointer;
        let screen = self.screens.get(screen_at(&self.screens, x, y)).map_or(area(0, 0, 1, 1), |s| s.area);
        match self.mode {
            Mode::Screen => screen,
            _ => window_at(&self.windows, x, y).unwrap_or(screen),
        }
    }
    /// The area is just being drawn or pulled, so everything else keeps out of the way.
    pub fn busy(&self) -> bool {
        self.fresh.is_some() || self.drag.is_some()
    }
    pub fn handles(&self) -> bool {
        self.doc.is_some() && matches!(self.tool, Tool::Cursor | Tool::Crop) && self.live.is_none()
    }
    /// Single pixels matter: while an area is looked for, drawn or pulled.
    pub fn loupe(&self) -> bool {
        match self.drag {
            Some(Drag::New { .. } | Drag::Pull { .. }) => true,
            None => self.doc.is_none() && self.mode == Mode::Area,
            _ => false,
        }
    }
    pub fn undoes(&self) -> bool {
        self.live.is_some() || self.doc.as_ref().is_some_and(|d| !d.past.is_empty())
    }
    pub fn redoes(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| !d.future.is_empty())
    }
    /// The number of the live mark if it is a step.
    pub fn live_number(&self) -> usize {
        let until = self.live.as_ref().and_then(|l| l.of).unwrap_or(usize::MAX);
        1 + self.marks().iter().take(until).filter(|m| matches!(m.kind, Kind::Step(_))).count()
    }
    /// What the colours and widths are for right now.
    pub fn options(&self) -> Option<Tool> {
        let of = |m: &Mark| match m.kind {
            Kind::Hide { .. } => Tool::Hide,
            Kind::Text { .. } => Tool::Text,
            Kind::Step(_) => Tool::Step,
            _ => Tool::Pen,
        };
        match self.tool {
            Tool::Cursor => self.selected.and_then(|i| self.marks().get(i)).map(|m| of(m)),
            Tool::Crop => None,
            t => Some(t),
        }
    }
    /// The frame around the selected mark.
    pub fn frame(&self) -> Option<Area> {
        if let Some(l) = &self.live {
            return (l.of.is_some() || self.caret.is_some()).then(|| l.mark.bounds());
        }
        self.selected.and_then(|i| self.marks().get(i)).map(|m| m.bounds())
    }
    pub fn caret(&self) -> Option<Area> {
        let (Some(at), Some(Live { mark, .. })) = (self.caret, &self.live) else { return None };
        let Kind::Text { at: from, text, .. } = &mark.kind else { return None };
        let size = mark.text_size();
        let before: String = text.chars().take(at).collect();
        let row = before.matches('\n').count() as f32;
        let x = (self.measure)(before.rsplit('\n').next().unwrap_or(""), size).0;
        let h = Mark::line_height(size);
        Some(area((from.0 + x).round() as i32, (from.1 + row * h + h * 0.08).round() as i32, (size / 12.0).ceil() as i32, (h * 0.84) as i32))
    }
    pub fn typing(&self) -> bool {
        self.caret.is_some()
    }
    fn scale_at(&self, x: i32, y: i32) -> f32 {
        self.screens.get(screen_at(&self.screens, x, y)).map_or(1.0, |s| s.scale)
    }
    fn reach(&self, units: f32) -> i32 {
        (units * self.scale_at(self.pointer.0, self.pointer.1)).round() as i32
    }
    fn mark_at(&self, x: i32, y: i32) -> Option<usize> {
        let by = self.reach(5.0) as f32;
        in_order(self.marks()).iter().rev().find(|(_, m, _)| m.hit(x, y, by)).map(|(i, ..)| *i)
    }
    pub fn cursor(&self) -> Pointer {
        let (x, y) = self.pointer;
        match (&self.drag, &self.doc) {
            (Some(Drag::Pull { grip, .. }), _) => return Pointer::Pull(*grip),
            (Some(Drag::Shift { .. } | Drag::Mark { .. }), _) => return Pointer::Move,
            (Some(_), _) => return Pointer::Cross,
            (None, None) => return if self.mode == Mode::Area { Pointer::Cross } else { Pointer::Arrow },
            _ => {}
        }
        let a = self.lit().unwrap_or_default();
        match self.tool {
            Tool::Cursor | Tool::Crop => match grip_at(a, x, y, self.reach(6.0)) {
                Some(g) => Pointer::Pull(g),
                None if self.tool == Tool::Crop => Pointer::Cross,
                None if self.mark_at(x, y).is_some() || a.contains(x, y) => Pointer::Move,
                None if self.marks().is_empty() => Pointer::Cross,
                None => Pointer::Arrow,
            },
            _ if !a.contains(x, y) => Pointer::Arrow,
            Tool::Text => Pointer::Text,
            _ if self.places && self.mark_at(x, y).is_some() => Pointer::Move,
            _ => Pointer::Cross,
        }
    }

    // What the person does.

    /// With Alt nothing sticks.
    fn lines(&self, x: i32, y: i32, m: Mods) -> (Option<i32>, Option<i32>) {
        if m.alt {
            (None, None)
        } else {
            snap(&self.windows, &self.screens, x, y, self.reach(7.0))
        }
    }
    fn choose(&mut self, a: Area) {
        if a.w > 0 && a.h > 0 {
            self.doc = Some(History::new(a));
            self.fresh = None;
        }
    }
    fn change(&mut self, run: Option<&'static str>, f: impl FnOnce(&mut Doc)) {
        if let Some(d) = &mut self.doc {
            d.change(run, f);
            self.revision += 1;
        }
    }
    fn new_mark(&self, kind: Kind, x: i32, y: i32) -> Mark {
        Mark { kind, color: COLORS[self.colors[self.other()]], level: self.level, scale: self.scale_at(x, y) }
    }

    pub fn down(&mut self, x: i32, y: i32, m: Mods) {
        self.pointer = (x, y);
        let p = (x as f32 + 0.5, y as f32 + 0.5);
        let start = Drag::New { from: Start { at: (x, y), lines: self.lines(x, y, m) }, far: false };
        let Some(a) = self.doc.as_ref().map(|d| d.now().area) else {
            self.drag = Some(start);
            return;
        };
        if self.typing() {
            // A click into the text moves the caret; one beside it ends the writing and does nothing else.
            match self.letter_at(p) {
                Some(i) => self.caret = Some(i),
                None => self.settle(),
            }
            return;
        }
        let grip = self.handles().then(|| grip_at(a, x, y, self.reach(6.0))).flatten();
        if let Some(grip) = grip {
            let at = |g: i8, from: i32, to: i32, v: i32| if g < 0 { from - v } else { to - v };
            self.drag = Some(Drag::Pull { grip, was: a, off: (at(grip.0, a.x, a.right(), x), at(grip.1, a.y, a.bottom(), y)) });
            return;
        }
        if self.places {
            self.selected = self.mark_at(x, y);
            if let Some(i) = self.selected {
                self.drag = Some(Drag::Mark { was: (*self.marks()[i]).clone(), from: (x, y) });
                return;
            }
            if self.marks().len() >= MOST_PLACES {
                return;
            }
        }
        match self.tool {
            Tool::Cursor => {
                self.selected = self.mark_at(x, y);
                self.drag = match self.selected {
                    Some(i) => Some(Drag::Mark { was: (*self.marks()[i]).clone(), from: (x, y) }),
                    None if a.contains(x, y) => Some(Drag::Shift { was: a, from: (x, y) }),
                    // Drawing the area anew is only offered while there is nothing on it.
                    None if self.marks().is_empty() => Some(start),
                    None => None,
                };
            }
            Tool::Crop => self.drag = Some(start),
            // Outside of the area nothing can be drawn.
            _ if !a.contains(x, y) => {}
            Tool::Text => match self.mark_at(x, y).filter(|i| matches!(self.marks()[*i].kind, Kind::Text { .. })) {
                Some(i) => {
                    self.lift(i);
                    self.caret = self.letter_at(p);
                }
                None => {
                    let mut mark = self.new_mark(Kind::Step(p), x, y);
                    // The pointer is in the middle of the first line.
                    let at = (x as f32, (y as f32 - Mark::line_height(mark.text_size()) / 2.0).round());
                    mark.kind = Kind::Text { at, text: String::new(), size: (0.0, 0.0) };
                    self.live = Some(Live { mark, of: None });
                    self.caret = Some(0);
                    self.fit();
                }
            },
            t => {
                let kind = match t {
                    Tool::Pen => Kind::Pen(vec![p]),
                    Tool::Marker => Kind::Marker(vec![p]),
                    Tool::Line => Kind::Line(p, p),
                    Tool::Arrow => Kind::Arrow(p, p),
                    Tool::Box => Kind::Box(p, p),
                    Tool::Ellipse => Kind::Ellipse(p, p),
                    Tool::Step => Kind::Step(p),
                    _ => hide::kind(&self.shots, area(x, y, 1, 1), self.style),
                };
                self.live = Some(Live { mark: self.new_mark(kind, x, y), of: None });
                self.drag = Some(Drag::Draw { from: p });
            }
        }
    }
    pub fn moved(&mut self, x: i32, y: i32, m: Mods) {
        self.pointer = (x, y);
        let p = (x as f32 + 0.5, y as f32 + 0.5);
        let all = self.all;
        let near = self.reach(4.0);
        let lines = self.lines(x, y, m);
        match self.drag.as_mut() {
            Some(Drag::New { from, far }) => {
                *far |= (x - from.at.0).abs().max((y - from.at.1).abs()) >= near;
                if *far && (self.doc.is_some() || self.mode == Mode::Area) {
                    self.fresh = span(*from, (x, y), lines).common(all);
                }
            }
            Some(Drag::Pull { grip, was, off }) => {
                let (grip, was, off) = (*grip, *was, *off);
                let (lx, ly) = self.lines(x + off.0, y + off.1, m);
                self.fresh = pull(was, grip, lx.unwrap_or(x + off.0), ly.unwrap_or(y + off.1)).common(all).or(self.fresh);
            }
            Some(Drag::Shift { was, from }) => self.fresh = Some(was.offset(x - from.0, y - from.1).within(all)),
            Some(Drag::Mark { was, from }) => {
                let by = (x - from.0, y - from.1);
                if self.live.is_some() || by.0.abs().max(by.1.abs()) >= near {
                    let mark = was.moved(by.0, by.1, &self.shots);
                    if self.live.is_none() {
                        self.revision += 1;
                    }
                    self.live = Some(Live { mark, of: self.selected });
                }
            }
            Some(Drag::Draw { from }) => {
                let from = *from;
                let clip = self.doc.as_ref().map_or(all, |d| d.now().area);
                let Some(l) = &mut self.live else { return };
                match &mut l.mark.kind {
                    // Points closer than a pixel only make the line restless.
                    Kind::Pen(v) if v.last() != Some(&p) => v.push(p),
                    Kind::Marker(v) if m.shift => *v = vec![from, even(from, p, false)],
                    Kind::Marker(v) if v.last() != Some(&p) => v.push(p),
                    Kind::Line(_, b) | Kind::Arrow(_, b) => *b = if m.shift { even(from, p, false) } else { p },
                    Kind::Box(_, b) | Kind::Ellipse(_, b) => *b = if m.shift { even(from, p, true) } else { p },
                    Kind::Step(c) => *c = p,
                    Kind::Hide { .. } => {
                        if let Some(a) = pixels_between(from, p).common(clip) {
                            l.mark.kind = hide::kind(&self.shots, a, self.style);
                        }
                    }
                    _ => {}
                }
            }
            None => {}
        }
    }
    pub fn up(&mut self, x: i32, y: i32, m: Mods) {
        self.moved(x, y, m);
        match self.drag.take() {
            Some(Drag::New { far, .. }) => match (self.fresh.take(), &self.doc) {
                (Some(a), None) => self.choose(a),
                (Some(a), Some(_)) => {
                    self.change(None, |d| d.area = a);
                    self.tool = Tool::Cursor;
                }
                // Only a click: it takes what is under it. In a window or on a screen it need not be a steady one.
                (None, None) if !far || self.mode != Mode::Area => self.choose(self.under()),
                _ => {}
            },
            Some(Drag::Pull { was, .. } | Drag::Shift { was, .. }) => {
                if let Some(a) = self.fresh.take().filter(|a| *a != was) {
                    self.change(None, |d| d.area = a);
                }
            }
            Some(Drag::Draw { from }) => {
                // A click with a tool that needs two points draws nothing.
                let far = (x as f32 - from.0).abs().max((y as f32 - from.1).abs()) >= self.reach(3.0) as f32;
                let one = self.live.as_ref().is_some_and(|l| matches!(l.mark.kind, Kind::Pen(_) | Kind::Step(_)));
                if far || one {
                    self.settle();
                } else {
                    self.live = None;
                }
            }
            Some(Drag::Mark { .. }) => self.settle(),
            None => {}
        }
    }
    /// The pointer was taken away in the middle of something, or Esc was pressed: as if it had not begun.
    pub fn cancel(&mut self) {
        if self.drag.take().is_some() {
            self.fresh = None;
            self.live = None;
            self.revision += 1;
        }
    }

    /// Take a mark up to change it.
    fn lift(&mut self, i: usize) {
        self.live = Some(Live { mark: (*self.marks()[i]).clone(), of: Some(i) });
        self.revision += 1;
    }
    /// Put the live mark down where it belongs.
    fn settle(&mut self) {
        self.caret = None;
        let Some(Live { mark, of }) = self.live.take() else { return };
        let empty = matches!(&mark.kind, Kind::Text { text, .. } if text.trim().is_empty());
        match (of, empty) {
            (Some(i), false) => self.change(None, |d| d.marks[i] = Rc::new(mark)),
            (Some(i), true) => {
                self.selected = None;
                self.change(None, |d| drop(d.marks.remove(i)));
            }
            (None, false) => self.change(None, |d| d.marks.push(Rc::new(mark))),
            (None, true) => {}
        }
    }

    // Writing.

    /// The size of a text follows its letters.
    fn fit(&mut self) {
        let Some(Live { mark, .. }) = &mut self.live else { return };
        let size = mark.text_size();
        if let Kind::Text { text, size: s, .. } = &mut mark.kind {
            let w = text.split('\n').map(|l| (self.measure)(l, size).0).fold(size * 0.2, f32::max);
            *s = (w.ceil(), Mark::line_height(size) * text.split('\n').count() as f32);
        }
    }
    fn letter_at(&self, p: Point) -> Option<usize> {
        let Live { mark, .. } = self.live.as_ref()?;
        let Kind::Text { at, text, size } = &mark.kind else { return None };
        let slack = 6.0 * mark.scale;
        if p.0 < at.0 - slack || p.0 > at.0 + size.0 + slack || p.1 < at.1 || p.1 >= at.1 + size.1 {
            return None;
        }
        let (em, row) = (mark.text_size(), ((p.1 - at.1) / Mark::line_height(mark.text_size())) as usize);
        let before: usize = text.split('\n').take(row).map(|l| l.chars().count() + 1).sum();
        let line: Vec<char> = text.split('\n').nth(row)?.chars().collect();
        let x = |n: usize| (self.measure)(&line[..n].iter().collect::<String>(), em).0;
        let nearest = (0..=line.len()).min_by(|a, b| (x(*a) - (p.0 - at.0)).abs().total_cmp(&(x(*b) - (p.0 - at.0)).abs()));
        Some(before + nearest?)
    }
    fn write(&mut self, key: Key, m: Mods) -> bool {
        let (Some(at), Some(Live { mark, .. })) = (self.caret, &mut self.live) else { return false };
        let Kind::Text { text, .. } = &mut mark.kind else { return false };
        let mut letters: Vec<char> = text.chars().collect();
        let line = |from: usize, v: &[char]| v[..from].iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1);
        let end = |from: usize, v: &[char]| v[from..].iter().position(|c| *c == '\n').map_or(v.len(), |i| from + i);
        let to = match key {
            Key::Char(_) if m.ctrl => return false,
            Key::Char(c) => {
                letters.insert(at, c);
                at + 1
            }
            Key::Enter if m.shift => {
                letters.insert(at, '\n');
                at + 1
            }
            Key::Enter | Key::Escape => {
                self.settle();
                return true;
            }
            Key::Backspace if at > 0 => {
                letters.remove(at - 1);
                at - 1
            }
            Key::Delete if at < letters.len() => {
                letters.remove(at);
                at
            }
            Key::Left => at.saturating_sub(1),
            Key::Right => (at + 1).min(letters.len()),
            Key::Home => line(at, &letters),
            Key::End => end(at, &letters),
            Key::Up | Key::Down => {
                let from = line(at, &letters);
                let next = if key == Key::Up { from.checked_sub(1).map(|e| line(e, &letters)) } else { Some(end(at, &letters) + 1).filter(|n| *n <= letters.len()) };
                next.map_or(at, |n| (n + at - from).min(end(n, &letters)))
            }
            // The rest is not for the tools either while somebody writes.
            _ => at,
        };
        *text = letters.into_iter().collect();
        self.caret = Some(to);
        self.fit();
        true
    }

    /// A key. Letters come as text unless Ctrl is held.
    pub fn key(&mut self, key: Key, m: Mods) -> Option<Out> {
        if self.write(key, m) {
            return None;
        }
        match key {
            Key::Char(c) if m.ctrl => return self.command(c, m),
            Key::Escape if m.repeat => {}
            Key::Escape if self.drag.is_some() => self.cancel(),
            Key::Escape if self.tool != Tool::Cursor && !self.places => self.tool = Tool::Cursor,
            Key::Escape if self.selected.is_some() => self.selected = None,
            Key::Escape => return Some(Out::Discard),
            _ if self.busy() && !matches!(key, Key::Left | Key::Right | Key::Up | Key::Down) => {}
            Key::Enter if self.chosen() => {
                return self.act(if self.places {
                    Do::Places
                } else if self.record.is_some() {
                    Do::Record
                } else {
                    Do::Copy
                })
            }
            Key::Enter => self.choose(self.under()),
            Key::Delete | Key::Backspace => {
                if let Some(i) = self.selected.take() {
                    self.change(None, |d| drop(d.marks.remove(i)));
                }
            }
            Key::Left => return self.nudge(-1, 0, m),
            Key::Right => return self.nudge(1, 0, m),
            Key::Up => return self.nudge(0, -1, m),
            Key::Down => return self.nudge(0, 1, m),
            Key::Char(_) if self.record.is_some() || self.places => {}
            Key::Char(c) => {
                let c = c.to_ascii_lowercase();
                if !self.chosen() {
                    let [r, g, b] = self.shots.color(self.pointer.0, self.pointer.1)?;
                    return (c == 'c' && self.loupe()).then(|| Out::Color(format!("#{r:02x}{g:02x}{b:02x}")));
                }
                if let Some((t, ..)) = TOOLS.iter().find(|t| t.3 == c) {
                    return self.act(Do::Tool(*t));
                }
            }
            _ => {}
        }
        None
    }
    fn command(&mut self, c: char, m: Mods) -> Option<Out> {
        // Undo is the one thing that may be held down.
        let does = match c {
            'z' if m.shift => Do::Redo,
            'z' => Do::Undo,
            'y' => Do::Redo,
            _ if m.repeat || !self.chosen() || self.record.is_some() || self.places => return None,
            'c' => Do::Copy,
            's' if m.shift => Do::SaveAs,
            's' => Do::Save,
            'p' => Do::Pin,
            _ => return None,
        };
        self.act(does)
    }
    /// By one pixel, with Ctrl by ten: the pointer, a mark or the area; with Shift the right and lower edge of the area.
    fn nudge(&mut self, dx: i32, dy: i32, m: Mods) -> Option<Out> {
        let k = if m.ctrl { 10 } else { 1 };
        let (dx, dy) = (dx * k, dy * k);
        let all = self.all;
        if !self.chosen() || self.drag.is_some() {
            let all = desktop(&self.screens);
            let (x, y) = self.pointer;
            return Some(Out::Pointer((x + dx).clamp(all.x, all.right() - 1), (y + dy).clamp(all.y, all.bottom() - 1)));
        }
        let a = self.doc.as_ref()?.now().area;
        if let Some(i) = self.selected {
            let mark = Rc::new(self.marks()[i].moved(dx, dy, &self.shots));
            self.change(Some("mark"), |d| d.marks[i] = mark);
        } else {
            let to = if m.shift { area(a.x, a.y, (a.w + dx).max(1), (a.h + dy).max(1)).common(all)? } else { a.offset(dx, dy).within(all) };
            if to != a {
                self.change(Some("area"), |d| d.area = to);
            }
        }
        None
    }

    /// A new colour, width or style also goes to the mark that is being written or is selected.
    fn restyle(&mut self, run: &'static str, f: impl Fn(&mut Mark, &Shots)) {
        if let Some(l) = &mut self.live {
            f(&mut l.mark, &self.shots);
            return self.fit();
        }
        let Some(i) = self.selected.filter(|_| self.tool == Tool::Cursor) else { return };
        self.lift(i);
        if let Some(l) = &mut self.live {
            f(&mut l.mark, &self.shots);
        }
        self.fit();
        if let Some(Live { mark, .. }) = self.live.take() {
            self.change(Some(run), |d| d.marks[i] = Rc::new(mark));
        }
    }
    pub fn act(&mut self, does: Do) -> Option<Out> {
        // Whatever is chosen next, what has been written so far stays.
        if self.typing() && !matches!(does, Do::Color(_) | Do::Level(_) | Do::Undo) {
            self.settle();
        }
        match does {
            Do::Mode | Do::Style => {}
            Do::Tool(t) => {
                self.tool = if t == self.tool { Tool::Cursor } else { t };
                self.selected = None;
            }
            Do::Color(i) => {
                let (i, of) = (i.min(COLORS.len() - 1), self.other());
                self.colors[of] = i;
                let c = COLORS[i];
                self.restyle("color", |m, _| m.color = c);
            }
            Do::Level(i) => {
                self.level = i.min(2);
                let l = self.level;
                self.restyle("level", |m, _| m.level = l);
            }
            Do::Undo if self.live.is_some() => {
                // What was just being written is the last thing done.
                (self.live, self.caret) = (None, None);
                self.revision += 1;
            }
            Do::Undo | Do::Redo => {
                self.selected = None;
                if let Some(d) = &mut self.doc {
                    if if does == Do::Undo { d.undo() } else { d.redo() } {
                        self.revision += 1;
                    }
                }
            }
            Do::Discard => return Some(Out::Discard),
            Do::System | Do::Microphone => {
                if let Some(h) = &mut self.record {
                    let on = if does == Do::System { &mut h.system } else { &mut h.microphone };
                    *on = !*on;
                }
            }
            _ if !self.chosen() => {}
            Do::Copy => return Some(Out::Copy),
            Do::Save => return Some(Out::Save),
            Do::SaveAs => return Some(Out::SaveAs),
            Do::Pin => return Some(Out::Pin),
            Do::Record => return self.record.map(|_| Out::Record),
            Do::Places => return self.places.then_some(Out::Places),
        }
        None
    }
    /// The chosen part of a choice.
    pub fn pick(&mut self, does: Do, i: usize) {
        match does {
            Do::Mode => self.mode = MODES[i.min(2)],
            Do::Style => {
                self.style = if i == 0 { Style::Blur } else { Style::Squares };
                let s = self.style;
                self.restyle("style", |m, shots| {
                    if let Kind::Hide { area, .. } = m.kind {
                        m.kind = hide::kind(shots, area, s);
                    }
                });
            }
            _ => {}
        }
    }
    /// Which of the two colours: 0 for the highlighter, in use or chosen.
    fn other(&self) -> usize {
        let chosen = self.selected.and_then(|i| self.marks().get(i)).filter(|_| self.tool == Tool::Cursor);
        (self.tool != Tool::Marker && !chosen.is_some_and(|m| matches!(m.kind, Kind::Marker(_)))) as usize
    }
    /// The style of what the options are for.
    pub fn look(&self) -> (mantel_kit::shapes::color::Color, usize, Style) {
        let marked = self.live.as_ref().map(|l| &l.mark).or_else(|| self.selected.and_then(|i| self.marks().get(i)).map(|m| &**m)).filter(|_| self.tool == Tool::Cursor || self.typing());
        match marked {
            Some(m) => (m.color, m.level, if let Kind::Hide { style, .. } = m.kind { style } else { self.style }),
            None => (COLORS[self.colors[self.other()]], self.level, self.style),
        }
    }
}

/// The tools in the order of the bar: what they are called, their glyph, and the letter that takes them.
pub const TOOLS: [(Tool, &str, &str, char); 11] = [
    (Tool::Cursor, "Select", "cursor", 'v'),
    (Tool::Crop, "Crop", "crop", 'c'),
    (Tool::Pen, "Pen", "pen", 'p'),
    (Tool::Marker, "Highlighter", "highlighter", 'h'),
    (Tool::Line, "Line", "", 'l'),
    (Tool::Arrow, "Arrow", "", 'a'),
    (Tool::Box, "Box", "rectangle", 'b'),
    (Tool::Ellipse, "Ellipse", "ellipse", 'e'),
    (Tool::Text, "Text", "text", 't'),
    (Tool::Step, "Number", "", 'n'),
    (Tool::Hide, "Hide", "pixelate", 'x'),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shots::Shot;

    #[test]
    fn what_is_recorded_is_only_chosen() {
        let mut s = session();
        s.record = Some(Hear { system: true, microphone: false });
        s.mode = Mode::Window;
        s.moved(150, 150, NONE);
        assert_eq!(s.key(Key::Enter, NONE), None);
        assert_eq!(s.lit(), Some(area(100, 100, 300, 200)));
        for k in "vcphlabetnx".chars() {
            assert_eq!(s.key(Key::Char(k), NONE), None);
            assert_eq!(s.tool, Tool::Cursor);
        }
        assert!("csp".chars().all(|k| s.key(Key::Char(k), CTRL).is_none()));
        s.act(Do::Microphone);
        s.act(Do::System);
        assert_eq!(s.record, Some(Hear { system: false, microphone: true }));
        assert_eq!(s.key(Key::Enter, NONE), Some(Out::Record));
        assert_eq!(s.key(Key::Escape, NONE), Some(Out::Discard));
    }

    #[test]
    fn places_are_put_moved_and_taken_back() {
        let whole = area(0, 0, 1000, 800);
        let shot = Shot { screen: Screen { area: whole, scale: 1.0 }, bgra: vec![0; 1000 * 800 * 4] };
        let mut s = Session::places(Shots::new(vec![shot]), Rc::new(|_, _| (0.0, 0.0)), (0, 0), &[(100, 100), (5000, 100)]);
        assert_eq!(s.chosen_places(), [(100, 100)], "one that is on no screen any more is left out");
        let click = |s: &mut Session, from: (i32, i32), to: (i32, i32)| {
            s.down(from.0, from.1, NONE);
            s.moved(to.0, to.1, NONE);
            s.up(to.0, to.1, NONE);
        };
        click(&mut s, (300, 200), (300, 200));
        click(&mut s, (500, 400), (500, 400));
        assert_eq!(s.chosen_places(), [(100, 100), (300, 200), (500, 400)]);
        // The one that is taken keeps its number.
        click(&mut s, (300, 200), (340, 260));
        assert_eq!(s.chosen_places(), [(100, 100), (340, 260), (500, 400)]);
        s.key(Key::Delete, NONE);
        assert_eq!(s.chosen_places(), [(100, 100), (500, 400)]);
        s.key(Key::Char('z'), CTRL);
        assert_eq!(s.chosen_places().len(), 3);
        // Nothing of a picture can be done here.
        assert!("csp".chars().all(|k| s.key(Key::Char(k), CTRL).is_none()));
        "vcphlabetx".chars().for_each(|k| drop(s.key(Key::Char(k), NONE)));
        assert_eq!((s.tool, s.lit()), (Tool::Step, Some(whole)));
        assert_eq!(s.key(Key::Enter, NONE), Some(Out::Places));
        s.selected = None;
        assert_eq!(s.key(Key::Escape, NONE), Some(Out::Discard));
        for i in 0..70 {
            click(&mut s, (20 + i % 10 * 90, 480 + i / 10 * 40), (20 + i % 10 * 90, 480 + i / 10 * 40));
        }
        assert_eq!(s.chosen_places().len(), MOST_PLACES);
    }

    const NONE: Mods = Mods { shift: false, ctrl: false, alt: false, repeat: false };
    const CTRL: Mods = Mods { ctrl: true, ..NONE };
    const SHIFT: Mods = Mods { shift: true, ..NONE };

    /// Two screens, the left one at 150 percent, and two windows on the right one.
    fn session() -> Session {
        let shot = |a: Area, scale: f32| Shot { screen: Screen { area: a, scale }, bgra: vec![255; (a.w * a.h * 4) as usize] };
        let shots = Shots::new(vec![shot(area(0, 0, 800, 600), 1.0), shot(area(-600, 0, 600, 400), 1.5)]);
        // Ten pixels per letter.
        Session::new(shots, vec![area(100, 100, 300, 200), area(200, 150, 400, 400)], Rc::new(|s, _| (s.chars().count() as f32 * 10.0, 20.0)), (400, 300))
    }
    fn drag(s: &mut Session, from: (i32, i32), to: (i32, i32)) {
        s.down(from.0, from.1, NONE);
        s.moved((from.0 + to.0) / 2, (from.1 + to.1) / 2, NONE);
        s.up(to.0, to.1, NONE);
    }
    fn chosen(a: (i32, i32), b: (i32, i32)) -> Session {
        let mut s = session();
        drag(&mut s, a, b);
        s
    }

    #[test]
    fn an_area_is_drawn_and_a_click_takes_a_window() {
        let s = chosen((-50, 20), (49, 79));
        assert_eq!(s.lit(), Some(area(-50, 20, 100, 60)), "over both screens");
        let mut s = session();
        assert_eq!(s.lit(), None);
        s.down(500, 400, NONE);
        s.up(502, 401, NONE);
        assert_eq!(s.lit(), Some(area(200, 150, 400, 400)));
        // An edge near that of a window sticks to it, but not with Alt.
        let s = chosen((97, 104), (500, 500));
        assert_eq!(s.lit().map(|a| (a.x, a.y)), Some((100, 100)));
        let mut s = session();
        let alt = Mods { alt: true, ..NONE };
        s.down(97, 104, alt);
        s.up(500, 500, alt);
        assert_eq!(s.lit().map(|a| (a.x, a.y)), Some((97, 104)));
    }
    #[test]
    fn windows_and_screens_light_up_and_are_taken() {
        let mut s = session();
        s.pick(Do::Mode, 1);
        s.moved(150, 120, NONE);
        assert_eq!(s.lit(), Some(area(100, 100, 300, 200)));
        s.moved(-10, 10, NONE);
        assert_eq!(s.lit(), Some(area(-600, 0, 600, 400)), "no window there: the screen");
        s.pick(Do::Mode, 2);
        s.moved(150, 120, NONE);
        drag(&mut s, (150, 120), (300, 300));
        assert_eq!(s.lit(), Some(area(0, 0, 800, 600)));
        assert!(s.chosen());
    }
    #[test]
    fn arrow_keys_go_by_single_pixels() {
        let mut s = session();
        assert_eq!(s.key(Key::Left, NONE), Some(Out::Pointer(399, 300)));
        s.pointer = (799, 0);
        assert_eq!(s.key(Key::Right, NONE), Some(Out::Pointer(799, 0)), "not off the screens");
        let mut s = chosen((450, 20), (549, 79));
        s.key(Key::Right, NONE);
        s.key(Key::Down, CTRL);
        assert_eq!(s.lit(), Some(area(451, 30, 100, 60)));
        s.key(Key::Left, SHIFT);
        assert_eq!(s.lit(), Some(area(451, 30, 99, 60)));
        s.act(Do::Undo);
        assert_eq!(s.lit(), Some(area(450, 20, 100, 60)), "a run of them is one step");
        assert!(!s.undoes());
    }
    #[test]
    fn everything_drawn_can_be_taken_back_and_done_again() {
        let mut s = chosen((420, 20), (700, 500));
        for (t, to) in [(Tool::Pen, (460, 60)), (Tool::Box, (500, 90)), (Tool::Step, (470, 70)), (Tool::Hide, (520, 100))] {
            s.tool = t;
            drag(&mut s, (440, 40), to);
        }
        assert_eq!(s.marks().len(), 4);
        s.tool = Tool::Crop;
        drag(&mut s, (430, 30), (560, 300));
        assert_eq!((s.lit(), s.tool), (Some(area(430, 30, 131, 271)), Tool::Cursor));
        let after = s.revision;
        s.key(Key::Char('z'), CTRL);
        assert_eq!(s.lit(), Some(area(420, 20, 281, 481)), "the crop first");
        assert_ne!(s.revision, after);
        (0..9).for_each(|_| drop(s.act(Do::Undo)));
        assert!(s.marks().is_empty() && s.chosen() && s.redoes() && !s.undoes());
        (0..9).for_each(|_| drop(s.act(Do::Redo)));
        assert_eq!((s.marks().len(), s.lit()), (4, Some(area(430, 30, 131, 271))));
        s.act(Do::Undo);
        s.tool = Tool::Line;
        drag(&mut s, (440, 40), (500, 200));
        assert!(!s.redoes(), "something new ends what could be done again");
        s.tool = Tool::Line;
        drag(&mut s, (440, 40), (441, 40));
        assert_eq!(s.marks().len(), 5, "a click draws no line");
    }
    #[test]
    fn marks_are_taken_moved_coloured_and_removed() {
        let mut s = chosen((420, 20), (700, 500));
        s.tool = Tool::Box;
        drag(&mut s, (440, 40), (500, 90));
        s.tool = Tool::Cursor;
        drag(&mut s, (470, 40), (480, 60));
        assert_eq!(s.selected, Some(0));
        let from = |s: &Session| if let Kind::Box(a, _) = s.marks()[0].kind { a } else { panic!() };
        assert_eq!(from(&s), (450.5, 60.5));
        s.act(Do::Color(3));
        s.act(Do::Color(2));
        assert_eq!(s.marks()[0].color, COLORS[2]);
        s.act(Do::Undo);
        assert_eq!(s.marks()[0].color, COLORS[0], "trying colours is one step");
        s.act(Do::Undo);
        assert_eq!(from(&s), (440.5, 40.5));
        s.down(470, 40, NONE);
        s.moved(600, 40, NONE);
        s.key(Key::Escape, NONE);
        assert_eq!(from(&s), (440.5, 40.5), "Esc in the middle leaves it where it was");
        s.up(600, 40, NONE);
        s.selected = Some(0);
        s.key(Key::Delete, NONE);
        assert!(s.marks().is_empty() && s.lit() == Some(area(420, 20, 281, 481)));
    }
    #[test]
    fn text_is_written_changed_and_not_left_empty() {
        let mut s = chosen((420, 20), (700, 500));
        s.act(Do::Tool(Tool::Text));
        let write = |s: &mut Session, t: &str| t.chars().for_each(|c| drop(s.key(Key::Char(c), NONE)));
        s.down(500, 100, NONE);
        s.up(500, 100, NONE);
        write(&mut s, "Pier");
        s.key(Key::Left, NONE);
        s.key(Key::Backspace, NONE);
        write(&mut s, "e");
        assert_eq!(s.caret().map(|c| c.x), Some(530));
        s.key(Key::End, NONE);
        s.key(Key::Enter, SHIFT);
        write(&mut s, "vp");
        assert_eq!(s.key(Key::Enter, NONE), None, "it ends the text and copies nothing");
        let text = |s: &Session| if let Kind::Text { text, .. } = &s.marks()[0].kind { text.clone() } else { panic!() };
        assert_eq!((text(&s).as_str(), s.typing(), s.tool), ("Pier\nvp", false, Tool::Text));
        // Clicked again it goes on where it was clicked.
        s.down(511, 100, NONE);
        s.up(511, 100, NONE);
        write(&mut s, "!");
        assert_eq!(s.key(Key::Char('s'), CTRL), Some(Out::Save));
        assert_eq!(text(&s), "P!ier\nvp");
        s.down(500, 300, NONE);
        s.up(500, 300, NONE);
        s.key(Key::Escape, NONE);
        assert_eq!(s.marks().len(), 1);
    }
    #[test]
    fn escape_goes_back_step_by_step_and_held_down_only_once() {
        let mut s = chosen((420, 20), (700, 500));
        s.act(Do::Tool(Tool::Pen));
        assert_eq!(s.key(Key::Escape, NONE), None);
        assert_eq!(s.tool, Tool::Cursor);
        assert_eq!(s.key(Key::Escape, Mods { repeat: true, ..NONE }), None);
        assert_eq!(s.key(Key::Escape, NONE), Some(Out::Discard));
        let mut s = session();
        s.down(10, 10, NONE);
        s.moved(200, 200, NONE);
        assert_eq!(s.key(Key::Escape, NONE), None);
        assert_eq!((s.lit(), s.chosen()), (None, false));
        s.pointer = (5, 5);
        assert_eq!(s.key(Key::Char('c'), NONE), Some(Out::Color("#ffffff".into())));
    }
    #[test]
    fn what_a_press_means_depends_on_where_it_is() {
        let mut s = chosen((420, 20), (700, 500));
        let at = |s: &mut Session, x, y| {
            s.moved(x, y, NONE);
            s.cursor()
        };
        assert_eq!(at(&mut s, 420, 200), Pointer::Pull(Grip(-1, 0)));
        assert_eq!(at(&mut s, 500, 200), Pointer::Move);
        assert_eq!(at(&mut s, 100, 200), Pointer::Cross);
        drag(&mut s, (700, 500), (650, 450));
        assert_eq!(s.lit(), Some(area(420, 20, 231, 431)));
        drag(&mut s, (500, 200), (-900, 200));
        assert_eq!(s.lit(), Some(area(-600, 20, 231, 431)), "stops at the edge of the screens");
        s.act(Do::Tool(Tool::Pen));
        assert_eq!(at(&mut s, -500, 100), Pointer::Cross);
        assert_eq!(at(&mut s, 300, 100), Pointer::Arrow);
        drag(&mut s, (300, 100), (310, 200));
        assert!(s.marks().is_empty(), "nothing is drawn beside the area");
    }
}
