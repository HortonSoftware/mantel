//! The one step that nobody can do for the person: loading the extension in the browser. The window is there until that is done.
use crate::{clip, lock};
use mantel_kit::compose::Gfx;
use mantel_kit::shapes::{rect, Rect};
use mantel_kit::window::{prepare_process, run, App, Handle, Options, Window};
use mantel_kit::{system, Act, Button, Corner, Fill, Height, Ink, Level, Space, State, Tone, Type, Ui};
use mantel_protocol::Look;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use windows::Win32::UI::WindowsAndMessaging::{PostQuitMessage, SetForegroundWindow};

/// No program may open this page, so the person does.
const PAGE: &str = "chrome://extensions";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    CopyPage,
    CopyFolder,
    Show,
}

/// What is in the window, without the window.
pub struct Form {
    pub folder: PathBuf,
    /// What was copied last.
    pub copied: Option<Do>,
    pub wrong: Option<String>,
}
impl Form {
    pub fn new(folder: PathBuf) -> Form {
        Form { folder, copied: None, wrong: None }
    }
    pub fn view(&self, ui: &mut Ui<Do>, area: Rect) {
        let t = *ui.t;
        let (edge, gap, tight) = (t.space(Space::Edge), t.space(Space::Gap), t.space(Space::Tight));
        let mut a = rect(area.x + edge, area.y + tight, area.w - 2.0 * edge, area.h - tight - edge);
        if let Some(w) = &self.wrong {
            ui.note(&mut a, Tone::Bad, w);
            a.cut_top(gap);
        }
        let folder = self.folder.to_string_lossy();
        let copy = |d| if self.copied == Some(d) { Button::new("Copied").glyph("check") } else { Button::new("Copy").glyph("copy") };
        self.step(ui, &mut a, "1", "Open this page in Chrome", Some(PAGE), vec![("page", copy(Do::CopyPage), Do::CopyPage)]);
        self.step(ui, &mut a, "2", "Switch on Developer mode, at the top right", None, vec![]);
        self.step(ui, &mut a, "3", "Load unpacked: choose this folder", Some(&folder), vec![("folder", copy(Do::CopyFolder), Do::CopyFolder), ("show", Button::new("Show").glyph("folder"), Do::Show)]);
        let line = a.cut_bottom(t.line(Type::Body));
        ui.progress("wait", line, "Waiting for Chrome", Level::Busy);
    }
    fn step(&self, ui: &mut Ui<Do>, a: &mut Rect, number: &str, title: &str, detail: Option<&str>, buttons: Vec<(&'static str, Button, Do)>) {
        let t = *ui.t;
        let (gap, h) = (t.space(Space::Gap), t.height(Height::Control));
        let (one, two) = (t.line(Type::Strong), t.line(Type::Caption));
        let mut card = a.cut_top(if detail.is_some() { one + two + 2.0 + 2.0 * gap } else { one + 2.0 * gap });
        a.cut_top(t.space(Space::Tight));
        ui.surface(card, Corner::Card, Fill::Card);
        card = card.inset(gap, gap);
        ui.text(card.cut_left(22.0), number, Type::Strong, Ink::Accent);
        for (id, b, act) in buttons.into_iter().rev() {
            let w = ui.button_width(&b);
            let r = card.cut_right(w);
            ui.button(id, r.center(w, h), b, act);
            card.cut_right(t.space(Space::Tight));
        }
        match detail {
            Some(d) => {
                ui.text(card.cut_top(one), title, Type::Strong, Ink::Text);
                ui.text(card.cut_bottom(two), d, Type::Caption, Ink::Dim);
            }
            None => ui.text(card, title, Type::Strong, Ink::Text),
        }
    }
}
pub fn size(text_scale: f32) -> (f32, f32) {
    let k = text_scale - 1.0;
    (540.0 * (1.0 + k * 0.6), 286.0 * (1.0 + k * 0.6))
}

struct Page(Form);
impl App for Page {
    type Action = Do;
    fn view(&mut self, ui: &mut Ui<Do>, area: Rect) {
        self.0.view(ui, area);
    }
    fn act(&mut self, act: Act<Do>, _: &mut State, window: Handle) {
        let f = &mut self.0;
        f.wrong = None;
        let folder = f.folder.to_string_lossy().into_owned();
        let copied = match act.action {
            Do::Show => {
                if clip::show(&f.folder).is_err() {
                    f.wrong = Some("The folder could not be opened.".into());
                }
                return;
            }
            Do::CopyPage => clip::copy(window.hwnd(), PAGE),
            Do::CopyFolder => clip::copy(window.hwnd(), &folder),
        };
        match copied {
            Ok(()) => f.copied = Some(act.action),
            Err(_) => f.wrong = Some("Another program has the clipboard.".into()),
        }
    }
    fn closed(&mut self) {
        // SAFETY: ends the loop of this thread, which has no other window.
        unsafe { PostQuitMessage(0) };
    }
}

#[derive(Default)]
struct Shared {
    look: Option<Look>,
    /// Some(None): it is just being made.
    window: Option<Option<Handle>>,
    /// It is done, also for a window that is not there yet.
    done: bool,
}
/// How the rest of the module reaches the window.
#[derive(Clone, Default)]
pub struct Door(Arc<Mutex<Shared>>);
impl Door {
    pub fn look(&self, look: Option<Look>) {
        let mut s = lock(&self.0);
        s.look = look;
        if let Some(Some(w)) = s.window {
            w.look(look);
        }
    }
    /// `title`: of the module that asks.
    pub fn open(&self, title: &'static str, folder: PathBuf) {
        let mut s = lock(&self.0);
        if let Some(there) = s.window {
            if let Some(w) = there {
                // SAFETY: a window that is gone needs nothing.
                let _ = unsafe { SetForegroundWindow(w.hwnd()) };
            }
            return;
        }
        (s.window, s.done) = (Some(None), false);
        let door = self.clone();
        std::thread::spawn(move || {
            let _ = door.show(title, folder);
            lock(&door.0).window = None;
        });
    }
    pub fn close(&self) {
        let mut s = lock(&self.0);
        s.done = true;
        if let Some(Some(w)) = s.window {
            w.close();
        }
    }
    fn show(&self, title: &str, folder: PathBuf) -> windows::core::Result<()> {
        prepare_process();
        // Before everything that draws, so that it goes after all of it.
        let _drawing = system::prepare_thread()?;
        let gfx = Gfx::new()?;
        let size = size(system::System::new()?.looks().text_scale);
        let look = lock(&self.0).look;
        let window = Window::new(&gfx, Options { title: title.into(), size, least: size, resizable: false, look, ..Options::default() }, Page(Form::new(folder)))?;
        {
            let mut s = lock(&self.0);
            if s.done {
                return Ok(());
            }
            s.window = Some(Some(window.handle()));
        }
        window.show();
        run()
    }
}
