//! The one step that nobody can do for the person: loading the extension in the browser. The window is there until that is done.
use crate::native::Browser;
use crate::{clip, lock};
use mantel_kit::compose::{Align, Gfx};
use mantel_kit::shapes::{rect, Rect};
use mantel_kit::window::{prepare_process, run, App, Handle, Options, Window};
use mantel_kit::{system, Act, Button, Corner, Fill, Height, Id, Ink, Level, Space, State, Tone, Type, Ui};
use mantel_protocol::Look;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    /// A new tab, with the address on the clipboard. No program may open the page itself, so the person pastes it.
    Open,
    CopyPage,
    CopyFolder,
    Show,
    /// Only to be dragged.
    Folder,
    Close,
}

/// What is in the window, without the window.
pub struct Form {
    pub browser: Browser,
    pub folder: PathBuf,
    /// What was copied last.
    pub copied: Option<Do>,
    pub wrong: Option<String>,
    /// It works: what it is, and what to do next.
    pub done: Option<Done>,
}
/// Two short lines.
pub type Done = (&'static str, &'static str);
impl Form {
    pub fn new(browser: Browser, folder: PathBuf) -> Form {
        Form { browser, folder, copied: None, wrong: None, done: None }
    }
    pub fn view(&self, ui: &mut Ui<Do>, area: Rect) {
        let t = *ui.t;
        let (edge, gap, tight) = (t.space(Space::Edge), t.space(Space::Gap), t.space(Space::Tight));
        let mut a = rect(area.x + edge, area.y + tight, area.w - 2.0 * edge, area.h - tight - edge);
        if let Some(d) = &self.done {
            return self.over(ui, a, d);
        }
        if let Some(w) = &self.wrong {
            ui.note(&mut a, Tone::Bad, w);
            a.cut_top(gap);
        }
        let folder = self.folder.to_string_lossy();
        let copy = |d| if self.copied == Some(d) { Button::new("Copied").glyph("check") } else { Button::new("Copy").glyph("copy") };
        let name = self.browser.name;
        let open = format!("Open {name}");
        // The one moment at which the person has to know this.
        let first = if self.copied == Some(Do::Open) { format!("Now press Ctrl+V and Enter in {name}") } else { format!("Open this page in {name}") };
        let mut ways = vec![("page", copy(Do::CopyPage), Do::CopyPage)];
        if self.browser.program.is_some() {
            ways.push(("open", Button::primary(&open), Do::Open));
        }
        self.step(ui, &mut a, "1", &first, Some(self.browser.page), ways);
        self.step(ui, &mut a, "2", "Switch on Developer mode there, and leave it on", None, vec![]);
        let last = if self.copied == Some(Do::CopyFolder) { "Load unpacked, Ctrl+V, Enter" } else { "Load unpacked: choose this folder" };
        self.step(ui, &mut a, "3", last, Some(&folder), vec![("folder", copy(Do::CopyFolder), Do::CopyFolder), ("show", Button::new("Show").glyph("folder"), Do::Show)]);
        let line = a.cut_bottom(t.line(Type::Body));
        ui.progress("wait", line, &format!("Waiting for {name}"), Level::Busy);
    }
    fn over(&self, ui: &mut Ui<Do>, mut a: Rect, (works, next): &Done) {
        let t = *ui.t;
        let foot = a.cut_bottom(t.height(Height::Control));
        let (sign, one, two) = (40.0, t.line(Type::Title), t.line(Type::Body));
        let gap = t.space(Space::Gap);
        let mut m = a.center(a.w, sign + gap + one + two);
        ui.glyph(m.cut_top(sign).center(sign, sign), "check", Ink::Good, "");
        m.cut_top(gap);
        ui.text_as(m.cut_top(one), works, Type::Title, Ink::Text, Align::Center);
        ui.text_as(m.cut_top(two), next, Type::Body, Ink::Dim, Align::Center);
        let b = Button::primary("Done");
        let w = ui.button_width(&b);
        ui.button("done", foot.center(w, foot.h), b, Do::Close);
    }
    fn step(&self, ui: &mut Ui<Do>, a: &mut Rect, number: &str, title: &str, detail: Option<&str>, buttons: Vec<(&'static str, Button, Do)>) {
        let t = *ui.t;
        let (gap, h) = (t.space(Space::Gap), t.height(Height::Control));
        let (one, two) = (t.line(Type::Strong), t.line(Type::Caption));
        let mut card = a.cut_top(if detail.is_some() { one + two + 2.0 + 2.0 * gap } else { one + 2.0 * gap });
        a.cut_top(t.space(Space::Tight));
        ui.surface(card, Corner::Card, Fill::Card);
        if number == "3" {
            ui.cell("drag".into(), card, t.corner(Corner::Card), title, detail.unwrap_or_default(), false, Do::Folder);
        }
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

struct Page(Form, Door);
impl App for Page {
    type Action = Do;
    fn view(&mut self, ui: &mut Ui<Do>, area: Rect) {
        self.0.done = lock(&self.1 .0).ready;
        self.0.view(ui, area);
    }
    fn drag(&mut self, _: Id, action: Do, _: &mut State, window: Handle) {
        if action == Do::Folder && clip::drag(window.hwnd(), &self.0.folder).is_err() {
            self.0.wrong = Some("The folder could not be dragged.".into());
        }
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
            Do::Folder => return,
            Do::Close => return window.close(),
            Do::Open | Do::CopyPage => clip::copy(window.hwnd(), f.browser.page),
            Do::CopyFolder => clip::copy(window.hwnd(), &folder),
        };
        match copied {
            Ok(()) => {
                f.copied = Some(act.action);
                let program = f.browser.program.as_ref().filter(|_| act.action == Do::Open);
                if program.is_some_and(|p| clip::new_tab(p).is_err()) {
                    (f.copied, f.wrong) = (None, Some(format!("{} could not be opened.", f.browser.name)));
                }
            }
            Err(_) => f.wrong = Some("Another program has the clipboard.".into()),
        }
    }
    fn closed(&mut self) {
        // SAFETY: ends the loop of this thread, which has no other window.
        unsafe { PostQuitMessage(0) };
    }
}

/// In the corner and above the others: the person needs it while the browser is in front, and the page of the browser stays free.
fn beside(window: HWND) {
    let mut r = RECT::default();
    let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: both structures live through the calls, and the size is set.
    unsafe {
        if GetWindowRect(window, &mut r).is_ok() && GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut i).as_bool() {
            let edge = (GetDpiForWindow(window) / 6) as i32;
            let (x, y) = (i.rcWork.right - (r.right - r.left) - edge, i.rcWork.bottom - (r.bottom - r.top) - edge);
            let _ = SetWindowPos(window, Some(HWND_TOPMOST), x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
}

#[derive(Default)]
struct Shared {
    look: Option<Look>,
    /// Some(None): it is just being made.
    window: Option<Option<Handle>>,
    /// It is done, also for a window that is not there yet.
    done: bool,
    /// The same, but the person is told.
    ready: Option<Done>,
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
    pub fn open(&self, title: &'static str, folder: PathBuf, browser: Browser) {
        let mut s = lock(&self.0);
        s.ready = None;
        if let Some(there) = s.window {
            if let Some(w) = there {
                // SAFETY: a window that is gone needs nothing.
                let _ = unsafe { SetForegroundWindow(w.hwnd()) };
                w.repaint();
            }
            return;
        }
        (s.window, s.done) = (Some(None), false);
        let door = self.clone();
        std::thread::spawn(move || {
            let _ = door.show(title, folder, browser);
            lock(&door.0).window = None;
        });
    }
    /// It works. Says so in the window, if that is there.
    pub fn done(&self, done: Done) {
        let mut s = lock(&self.0);
        s.ready = Some(done);
        if let Some(Some(w)) = s.window {
            w.repaint();
        }
    }
    pub fn close(&self) {
        let mut s = lock(&self.0);
        s.done = true;
        if let Some(Some(w)) = s.window {
            w.close();
        }
    }
    fn show(&self, title: &str, folder: PathBuf, browser: Browser) -> windows::core::Result<()> {
        prepare_process();
        // Before everything that draws, so that it goes after all of it.
        let _drawing = system::prepare_thread()?;
        let gfx = Gfx::new()?;
        let size = size(system::System::new()?.looks().text_scale);
        let look = lock(&self.0).look;
        let window = Window::new(&gfx, Options { title: title.into(), size, least: size, resizable: false, look, ..Options::default() }, Page(Form::new(browser, folder), self.clone()))?;
        beside(window.handle().hwnd());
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
