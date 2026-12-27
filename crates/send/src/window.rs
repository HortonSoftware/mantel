//! The one window: files to drop and the code for them on one page, a code to enter and what comes on the other.

use crate::post::{Done, Face, Going, No, Phase, Post, Which};
use crate::show::{detail, outcome, share, state};
use crate::{clip, lock};
use mantel_kit::compose::Gfx;
use mantel_kit::dropped::Files;
use mantel_kit::shapes::{rect, Rect};
use mantel_kit::window::{prepare_process, run, App, Handle, Options, Window};
use mantel_kit::{system, Act, Button, Corner, Field, Fill, Height, Id, Ink, Key, Level, Line, Mods, Row, Space, State, Tone, Type, Ui, Value};
use mantel_protocol::Look;
use mantel_protocol::Value as Json;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use windows::Win32::UI::WindowsAndMessaging::{PostQuitMessage, SetForegroundWindow};

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Page,
    Files,
    Folder,
    Copy,
    Code,
    Receive,
    Yes,
    No,
    Cancel(bool),
    Show(u64),
}

/// What is in the window, without the window.
pub struct Form {
    pub page: Which,
    pub code: Line,
    /// Files are held over it.
    pub over: bool,
    /// What was wrong with what was asked last.
    pub wrong: Option<String>,
}
impl Form {
    pub fn new(page: Which) -> Form {
        Form { page, code: Line::default(), over: false, wrong: None }
    }
    pub fn view(&self, ui: &mut Ui<Do>, face: &Face, area: Rect) {
        let t = *ui.t;
        let (edge, gap, tight) = (t.space(Space::Edge), t.space(Space::Gap), t.space(Space::Tight));
        let mut a = rect(area.x + edge, area.y + tight, area.w - 2.0 * edge, area.h - tight - edge);
        ui.choice("page", a.cut_top(t.height(Height::Choice)), "What to do", &["Send", "Receive"], usize::from(self.page == Which::Receive), Do::Page);
        a.cut_top(edge);
        let sending = self.page == Which::Send;
        let now = if sending { &face.out } else { &face.inn };
        let last = face.last(sending).filter(|_| now.is_none());
        // Why something failed needs more room than a row has.
        if let Some(why) = self.wrong.as_ref().or(last.and_then(|d| d.result.as_ref().err())) {
            ui.note(&mut a, Tone::Bad, why);
            a.cut_top(gap);
        }
        let last = last.filter(|d| d.result.is_ok());
        match now {
            Some(g) => going(ui, a, g, sending),
            None if sending => self.send(ui, a, last),
            None => self.receive(ui, a, last),
        }
    }
    fn send(&self, ui: &mut Ui<Do>, mut a: Rect, last: Option<&Done>) {
        let t = *ui.t;
        if let Some(d) = last {
            over(ui, a.cut_bottom(ui.row_height(true)), d);
            a.cut_bottom(t.space(Space::Gap));
        }
        ui.surface(a, Corner::Card, if self.over { Fill::Raised } else { Fill::Well });
        let (h, gap) = (t.height(Height::Control), t.space(Space::Gap));
        let line = t.line(Type::Strong);
        let mut m = a.center(a.w, line + 2.0 * gap + h);
        let words = "Drop files here";
        let lead = t.glyph() + t.space(Space::Tight);
        let mut top = m.cut_top(line);
        let w = lead + ui.width(words, Type::Strong) + 1.0;
        top = top.center(w, line);
        let (dim, ink) = if self.over { (Ink::OnRaised, Ink::OnRaised) } else { (Ink::Dim, Ink::Text) };
        ui.glyph(top.cut_left(lead).center(t.glyph(), t.glyph()), "upload", dim, "");
        ui.text(top, words, Type::Strong, ink);
        let (files, folder) = (Button::new("Files").glyph("file"), Button::new("Folder").glyph("folder"));
        let (wf, wd) = (ui.button_width(&files), ui.button_width(&folder));
        let mut row = m.cut_bottom(h).center(wf + gap + wd, h);
        ui.button("files", row.cut_left(wf), files, Do::Files);
        ui.button("folder", row.cut_right(wd), folder, Do::Folder);
    }
    fn receive(&self, ui: &mut Ui<Do>, mut a: Rect, last: Option<&Done>) {
        let t = *ui.t;
        let mut line = a.cut_top(t.height(Height::Field));
        let go = Button::primary("Receive").disabled(self.code.text().trim().is_empty());
        let b = line.cut_right(ui.button_width(&go));
        line.cut_right(t.space(Space::Gap));
        let text = self.code.text();
        ui.field("code", line, Field { label: "Code", text: &text, caret: self.code.caret(), select: Some(self.code.marked()), glyph: Some("key".into()), ..Field::default() }, Do::Code);
        ui.button("receive", b.center(b.w, t.height(Height::Control)), go, Do::Receive);
        if let Some(d) = last {
            over(ui, a.cut_bottom(ui.row_height(true)), d);
        }
    }
}

/// The last one that went well.
fn over(ui: &mut Ui<Do>, r: Rect, d: &Done) {
    let there = d.result.as_ref().is_ok_and(Option::is_some);
    let row = Row { title: &d.name, detail: &outcome(d), glyph: Some("check".into()), end: if there { 36.0 } else { 0.0 }, ..Default::default() };
    ui.row("last", r, row, None, |ui, end| {
        if there {
            ui.icon_button("show", end.center(30.0, 30.0), "folder", "Show in folder", false, Do::Show(d.id));
        }
    });
}

fn going(ui: &mut Ui<Do>, mut a: Rect, g: &Going, sending: bool) {
    let t = *ui.t;
    let (gap, h) = (t.space(Space::Gap), t.height(Height::Control));
    let mut buttons = a.cut_bottom(h);
    let title = if g.name.is_empty() { state(g, sending).unwrap_or_default() } else { g.name.clone() };
    ui.text(a.cut_top(t.line(Type::Heading) + 2.0), &title, Type::Heading, Ink::Text);
    if g.bytes > 0 || !g.name.is_empty() {
        ui.text(a.cut_top(t.line(Type::Caption) + 2.0), &detail(g), Type::Caption, Ink::Dim);
    }
    a.cut_top(gap);
    match &g.phase {
        Phase::Waiting(code) => {
            // Most codes have room for the largest letters, but words can be long.
            let size = [Type::Display, Type::Title, Type::Heading].into_iter().find(|s| ui.width(code, *s) < a.w - 2.0 * gap).unwrap_or(Type::Body);
            let mut card = a.cut_top(t.line(size) + 3.0 * gap);
            ui.surface(card, Corner::Card, Fill::Well);
            card.cut_left(gap);
            ui.text(card, code, size, Ink::Text);
        }
        Phase::Asking if !sending => {}
        _ => {
            ui.progress("level", a.cut_top(t.line(Type::Body)), if sending { "Sending" } else { "Receiving" }, share(g).map_or(Level::Busy, |s| Level::Share(s as f32)));
        }
    }
    a.cut_top(t.space(Space::Tight));
    if let Some(s) = state(g, sending).filter(|s| *s != title) {
        ui.text(a.cut_top(t.line(Type::Caption) + 2.0), &s, Type::Caption, Ink::Dim);
    }
    let mut put = |ui: &mut Ui<Do>, id: &'static str, b: Button, action: Do| {
        ui.button(id, buttons.cut_right(ui.button_width(&b)), b, action);
        buttons.cut_right(gap);
    };
    match &g.phase {
        Phase::Asking if !sending => {
            put(ui, "yes", Button::primary("Save"), Do::Yes);
            put(ui, "no", Button::new("No"), Do::No);
        }
        Phase::Waiting(_) => {
            put(ui, "copy", Button::primary("Copy").glyph("copy"), Do::Copy);
            put(ui, "cancel", Button::new("Cancel"), Do::Cancel(sending));
        }
        _ => put(ui, "cancel", Button::new("Cancel"), Do::Cancel(sending)),
    }
}

pub fn size(text_scale: f32) -> (f32, f32) {
    let k = text_scale - 1.0;
    (440.0 * (1.0 + k * 0.5), 320.0 * (1.0 + k * 0.6))
}

struct Page {
    post: Arc<Post>,
    form: Arc<Mutex<Form>>,
    /// Set once the window is there.
    files: Rc<RefCell<Option<Files>>>,
    picking: Arc<AtomicBool>,
}

/// What was asked is under way, or the window says why not.
fn told(form: &Arc<Mutex<Form>>, window: Handle) -> Box<dyn FnOnce(Result<Json, No>) + Send> {
    let form = form.clone();
    Box::new(move |r| {
        // Once it has begun, the end of it is in the face.
        if let Err(no) = r.map(drop) {
            if no.0 != "failed" {
                lock(&form).wrong = Some(no.1);
                window.repaint();
            }
        }
    })
}
impl Page {
    fn receive(&self, st: &mut State, window: Handle) {
        let text = {
            let mut f = lock(&self.form);
            f.wrong = None;
            f.code.text()
        };
        if text.trim().is_empty() {
            return;
        }
        if crate::code::read(&text).is_some() {
            // A code is good for one time.
            lock(&self.form).code = Line::default();
        } else {
            st.set_focus("code", true);
        }
        self.post.receive(&text, told(&self.form, window));
    }
    fn pick(&self, folder: bool, window: Handle) {
        if self.picking.swap(true, SeqCst) {
            return;
        }
        let (post, form, picking) = (self.post.clone(), self.form.clone(), self.picking.clone());
        std::thread::spawn(move || {
            let paths = clip::pick(window, folder);
            picking.store(false, SeqCst);
            if !paths.is_empty() {
                lock(&form).wrong = None;
                post.send(paths, told(&form, window));
            }
        });
    }
}

impl App for Page {
    type Action = Do;
    fn view(&mut self, ui: &mut Ui<Do>, area: Rect) {
        let face = self.post.face();
        let mut f = lock(&self.form);
        f.over = self.files.borrow().as_ref().is_some_and(Files::over);
        f.view(ui, &face, area);
    }
    fn act(&mut self, act: Act<Do>, st: &mut State, window: Handle) {
        match (act.action, act.value) {
            (Do::Page, Some(Value::Pick(i))) => {
                let mut f = lock(&self.form);
                (f.page, f.wrong) = (if i == 1 { Which::Receive } else { Which::Send }, None);
            }
            (Do::Page, _) => {}
            (Do::Code, Some(Value::Letter(at, mark))) => lock(&self.form).code.go(at, mark),
            (Do::Code, Some(Value::Text(text))) => lock(&self.form).code = Line::new(&text),
            (Do::Code, _) => {}
            (Do::Files, _) => self.pick(false, window),
            (Do::Folder, _) => self.pick(true, window),
            (Do::Copy, _) => {
                if self.post.code().is_some_and(|c| clip::copy(&c).is_err()) {
                    lock(&self.form).wrong = Some("Another program has the clipboard.".into());
                }
            }
            (Do::Receive, _) => self.receive(st, window),
            (Do::Yes, _) => drop(self.post.answer(true)),
            (Do::No, _) => drop(self.post.answer(false)),
            (Do::Cancel(sending), _) => self.post.cancel(if sending { Which::Send } else { Which::Receive }),
            (Do::Show(id), _) => {
                if self.post.place(id).is_none_or(|p| clip::show(&p).is_err()) {
                    lock(&self.form).wrong = Some("It is not there any more.".into());
                }
            }
        }
    }
    fn key(&mut self, key: Key, m: Mods, st: &mut State, window: Handle) -> bool {
        if st.focus() != Some(Id::from("code")) {
            return false;
        }
        match key {
            Key::Enter => self.receive(st, window),
            Key::Char('v') if m.ctrl => {
                let Some(text) = window.copied() else { return false };
                // On one line, whatever it was copied from.
                lock(&self.form).code.insert(&text.split_whitespace().collect::<Vec<_>>().join(" "));
            }
            _ => return lock(&self.form).code.key(key, m),
        }
        true
    }
    /// What is under way goes on: the bar shows it.
    fn close(&mut self) -> bool {
        self.files.take();
        true
    }
    fn closed(&mut self) {
        // SAFETY: ends the loop of this thread, which has no other window.
        unsafe { PostQuitMessage(0) };
    }
}

struct Open {
    /// None: it is just being made.
    window: Option<Handle>,
    form: Arc<Mutex<Form>>,
}
#[derive(Default)]
struct Shared {
    look: Mutex<Option<Look>>,
    open: Mutex<Option<Open>>,
}
impl Shared {
    fn window(&self) -> Option<Handle> {
        lock(&self.open).as_ref()?.window
    }
}

/// How the rest of the module reaches the window.
pub struct Door {
    post: Arc<Post>,
    shared: Arc<Shared>,
}
impl Door {
    pub fn new(post: Arc<Post>) -> Door {
        Door { post, shared: Arc::default() }
    }
    /// How the bar looks now. None: as Windows says.
    pub fn look(&self, look: Option<Look>) {
        *lock(&self.shared.look) = look;
        if let Some(w) = self.shared.window() {
            w.look(look);
        }
    }
    pub fn repaint(&self) {
        if let Some(w) = self.shared.window() {
            w.repaint();
        }
    }
    /// Shows the window, or brings the one that is there to the front.
    pub fn open(&self, page: Which) {
        let mut open = lock(&self.shared.open);
        if let Some(there) = &*open {
            lock(&there.form).page = page;
            if let Some(w) = there.window {
                w.repaint();
                // SAFETY: a window that is gone needs nothing.
                let _ = unsafe { SetForegroundWindow(w.hwnd()) };
            }
            return;
        }
        let form = Arc::new(Mutex::new(Form::new(page)));
        *open = Some(Open { window: None, form: form.clone() });
        drop(open);
        let (post, shared) = (self.post.clone(), self.shared.clone());
        std::thread::spawn(move || {
            let _ = show(post, form, &shared);
            *lock(&shared.open) = None;
        });
    }
}

fn show(post: Arc<Post>, form: Arc<Mutex<Form>>, shared: &Arc<Shared>) -> windows::core::Result<()> {
    prepare_process();
    // Before everything that draws, so that it goes after all of it.
    let _drawing = system::prepare_thread()?;
    let gfx = Gfx::new()?;
    let size = size(system::System::new()?.looks().text_scale);
    let look = *lock(&shared.look);
    let files = Rc::default();
    let page = Page { post: post.clone(), form: form.clone(), files: Rc::clone(&files), picking: Arc::default() };
    let window = Window::new(&gfx, Options { title: "Send Files".into(), size, least: size, resizable: false, look, ..Options::default() }, page)?;
    let handle = window.handle();
    let to = form.clone();
    // Without it there are still the buttons.
    let taken = Files::onto(handle, move |paths| {
        let mut f = lock(&to);
        (f.page, f.wrong) = (Which::Send, None);
        drop(f);
        post.send(paths, told(&to, handle));
        handle.repaint();
    });
    *files.borrow_mut() = taken.ok();
    if let Some(o) = &mut *lock(&shared.open) {
        o.window = Some(handle);
    }
    window.show();
    run()
}
