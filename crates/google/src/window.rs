//! The one window: the client ID and secret of the project, and the way into the browser.

use crate::engine::{Engine, Phase};
use crate::lock;
use crate::module::sign_in_from_window;
use crate::sign::Client;
use mantel_kit::compose::Gfx;
use mantel_kit::shapes::{rect, Rect};
use mantel_kit::window::{prepare_process, run, App, Handle, Options, Window};
use mantel_kit::{system, Act, Button, Field, Height, Id, Key, Mods, Space, State, Tokens, Tone, Ui, Value};
use mantel_protocol::Look;
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{HGLOBAL, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, PostQuitMessage, SetForegroundWindow, WM_THEMECHANGED};

/// Where Google sets up a project for one person in one step.
const PAGE: &str = "https://console.cloud.google.com/auth/overview/personal";
/// Longer than any of the two.
const MOST: usize = 512;

/// A line of text being written. Places count letters.
#[derive(Clone, Default)]
pub struct Line {
    text: Vec<char>,
    caret: usize,
    /// The other end of what is marked.
    anchor: usize,
}

impl Line {
    pub fn new(text: &str) -> Self {
        let text: Vec<char> = text.chars().filter(|c| !c.is_control()).take(MOST).collect();
        Self { caret: text.len(), anchor: text.len(), text }
    }
    pub fn text(&self) -> String {
        self.text.iter().collect()
    }
    fn marked(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }
    pub fn insert(&mut self, text: &str) {
        let (from, to) = self.marked();
        let room = MOST - (self.text.len() - (to - from));
        let new: Vec<char> = text.chars().filter(|c| !c.is_control()).take(room).collect();
        self.caret = from + new.len();
        self.anchor = self.caret;
        self.text.splice(from..to, new);
    }
    fn go(&mut self, to: usize, mark: bool) {
        self.caret = to.min(self.text.len());
        if !mark {
            self.anchor = self.caret;
        }
    }
    /// True if the key was one for writing.
    pub fn key(&mut self, key: Key, m: Mods) -> bool {
        let (from, to) = self.marked();
        let some = from != to;
        match key {
            Key::Char('a') if m.ctrl => (self.anchor, self.caret) = (0, self.text.len()),
            Key::Char(c) if !m.ctrl => self.insert(&c.to_string()),
            Key::Left if some && !m.shift => self.go(from, false),
            Key::Right if some && !m.shift => self.go(to, false),
            Key::Left => self.go(self.caret.saturating_sub(1), m.shift),
            Key::Right => self.go(self.caret + 1, m.shift),
            Key::Home => self.go(0, m.shift),
            Key::End => self.go(usize::MAX, m.shift),
            Key::Backspace | Key::Delete => {
                if !some {
                    self.anchor = if key == Key::Delete { (self.caret + 1).min(self.text.len()) } else { self.caret.saturating_sub(1) };
                }
                self.insert("");
            }
            _ => return false,
        }
        true
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Id,
    Secret,
    Page,
    Go,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Writing,
    /// The person is in the browser.
    Away,
    Wrong(&'static str),
    Done,
}

/// What is in the window, without the window.
pub struct Form {
    pub id: Line,
    pub secret: Line,
    pub status: Status,
}

impl Form {
    pub fn view(&self, ui: &mut Ui<Do>, area: Rect) {
        let t = *ui.t;
        let (edge, gap, tight) = (t.space(Space::Edge), t.space(Space::Gap), t.space(Space::Tight));
        let mut a = rect(area.x + edge, area.y + tight, area.w - 2.0 * edge, area.h - tight - edge);
        let away = self.status == Status::Away;
        let h = t.height(Height::Field);
        for (name, label, line, action) in [("id", "Client ID", &self.id, Do::Id), ("secret", "Client secret", &self.secret, Do::Secret)] {
            let text = line.text();
            let field = Field { label, text: &text, caret: line.caret, select: Some(line.marked()), secret: action == Do::Secret, disabled: away, ..Field::default() };
            ui.field(name, a.cut_top(h), field, action);
            a.cut_top(gap);
        }
        match self.status {
            Status::Wrong(why) => ui.note(&mut a, Tone::Bad, why),
            Status::Away => ui.note(&mut a, Tone::Neutral, "Sign in in the browser"),
            _ => {}
        }
        let mut line = a.cut_bottom(t.height(Height::Control));
        let (go, action) = if away { (Button::new("Cancel"), Do::Cancel) } else { (Button::primary("Sign in"), Do::Go) };
        ui.button("go", line.cut_right(ui.button_width(&go)), go, action);
        let page = Button::new("Create a project").glyph("open");
        ui.button("page", line.cut_left(ui.button_width(&page)), page, Do::Page);
    }

    /// The file from Google holds both, wherever it is pasted.
    pub fn paste(&mut self, into: &Do, text: &str) {
        if let Some((id, secret)) = Client::from_file(text) {
            (self.id, self.secret) = (Line::new(&id), Line::new(&secret));
        } else {
            match into {
                Do::Secret => self.secret.insert(text.trim()),
                _ => self.id.insert(text.trim()),
            }
        }
    }
    fn line(&mut self, which: &Do) -> &mut Line {
        match which {
            Do::Secret => &mut self.secret,
            _ => &mut self.id,
        }
    }
}

pub fn size(text_scale: f32) -> (f32, f32) {
    let k = text_scale - 1.0;
    (460.0 * (1.0 + k * 0.5), 256.0 * (1.0 + k * 0.7))
}

struct Page {
    engine: Arc<Engine>,
    setup: Arc<Shared>,
    form: Arc<Mutex<Form>>,
}

impl App for Page {
    type Action = Do;
    fn view(&mut self, ui: &mut Ui<Do>, area: Rect) {
        lock(&self.form).view(ui, area);
    }
    fn act(&mut self, act: Act<Do>, st: &mut State, window: Handle) {
        match (&act.action, act.value) {
            (Do::Id | Do::Secret, Some(Value::Letter(at, mark))) => lock(&self.form).line(&act.action).go(at, mark),
            (Do::Id | Do::Secret, Some(Value::Text(text))) => *lock(&self.form).line(&act.action) = Line::new(&text),
            (Do::Id | Do::Secret, _) => {}
            (Do::Page, _) => drop(self.engine.open(Some(PAGE.into()))),
            (Do::Cancel, _) => self.engine.cancel_sign_in(),
            (Do::Go, _) => self.go(st, window),
        }
    }
    fn key(&mut self, key: Key, m: Mods, st: &mut State, window: Handle) -> bool {
        let which = match st.focus() {
            Some(f) if f == Id::from("id") => Do::Id,
            Some(f) if f == Id::from("secret") => Do::Secret,
            _ => return false,
        };
        if lock(&self.form).status == Status::Away {
            return false;
        }
        match key {
            Key::Enter => self.go(st, window),
            Key::Char('v') if m.ctrl => {
                let Some(text) = copied(window) else { return false };
                lock(&self.form).paste(&which, &text);
            }
            _ => return lock(&self.form).line(&which).key(key, m),
        }
        true
    }
    fn tokens(&self, from_windows: Tokens) -> Tokens {
        let look = *lock(&self.setup.look);
        look.and_then(|l| Some(system::System::new().ok()?.looks().like(&l).tokens())).unwrap_or(from_windows)
    }
    fn close(&mut self) -> bool {
        // Nobody would see how it ends.
        if lock(&self.form).status == Status::Away {
            self.engine.cancel_sign_in();
        }
        true
    }
    fn closed(&mut self) {
        // SAFETY: ends the loop of this thread, which has no other window.
        unsafe { PostQuitMessage(0) };
    }
}

impl Page {
    fn go(&self, st: &mut State, window: Handle) {
        let mut form = lock(&self.form);
        if form.status == Status::Away {
            return;
        }
        if let Err(no) = self.engine.set_client(&form.id.text(), &form.secret.text()) {
            form.status = Status::Wrong(no.1);
            st.set_focus("id", false);
            return;
        }
        form.status = Status::Away;
        let (engine, form) = (self.engine.clone(), self.form.clone());
        std::thread::spawn(move || {
            let result = sign_in_from_window(&engine);
            lock(&form).status = match result {
                Ok(()) => Status::Done,
                Err(why) => Status::Wrong(why),
            };
            if result.is_ok() {
                window.close();
            } else {
                window.repaint();
            }
        });
    }
}

/// What was copied, if it is text. Only when the person pastes.
fn copied(window: Handle) -> Option<String> {
    // SAFETY: the memory belongs to the clipboard and stays while it is open; what is read stays within its size.
    unsafe {
        OpenClipboard(Some(window.hwnd())).ok()?;
        let text = GetClipboardData(CF_UNICODETEXT.0 as u32).ok().and_then(|h| {
            let h = HGLOBAL(h.0);
            let p = GlobalLock(h) as *const u16;
            if p.is_null() {
                return None;
            }
            // More than a file with a client ever has is not one.
            let all = std::slice::from_raw_parts(p, (GlobalSize(h) / 2).min(16 * 1024));
            let end = all.iter().position(|c| *c == 0).unwrap_or(all.len());
            let text = String::from_utf16_lossy(&all[..end]);
            let _ = GlobalUnlock(h);
            Some(text)
        });
        let _ = CloseClipboard();
        text
    }
}

#[derive(Default)]
struct Shared {
    look: Mutex<Option<Look>>,
    /// The window, while there is one. Without a handle it is just being made.
    open: Mutex<Option<Option<Handle>>>,
}

pub struct Setup {
    engine: Arc<Engine>,
    shared: Arc<Shared>,
}

impl Setup {
    pub fn new(engine: Arc<Engine>) -> Self {
        Self { engine, shared: Arc::default() }
    }
    /// How the bar looks now. None: as Windows says.
    pub fn look(&self, look: Option<Look>) {
        *lock(&self.shared.look) = look;
        if let Some(Some(w)) = *lock(&self.shared.open) {
            // The same word that Windows sends when its own looks change.
            // SAFETY: a window that is gone needs nothing.
            let _ = unsafe { PostMessageW(Some(w.hwnd()), WM_THEMECHANGED, WPARAM(0), LPARAM(0)) };
        }
    }
    /// Shows the window, or brings the one that is there to the front.
    pub fn open(&self) {
        let mut open = lock(&self.shared.open);
        if let Some(there) = *open {
            if let Some(w) = there {
                // SAFETY: as above.
                let _ = unsafe { SetForegroundWindow(w.hwnd()) };
            }
            return;
        }
        *open = Some(None);
        drop(open);
        let (engine, shared) = (self.engine.clone(), self.shared.clone());
        std::thread::spawn(move || {
            let _ = show(engine, &shared);
            *lock(&shared.open) = None;
        });
    }
}

fn show(engine: Arc<Engine>, shared: &Arc<Shared>) -> windows::core::Result<()> {
    prepare_process();
    system::prepare_thread()?;
    let gfx = Gfx::new()?;
    let size = size(system::System::new()?.looks().text_scale);
    // The secret is not shown again, not even as dots.
    let id = engine.with(|s| s.client.as_ref().filter(|_| s.phase != Phase::BadClient).map(|c| c.id.clone())).unwrap_or_default();
    let form = Form { id: Line::new(&id), secret: Line::default(), status: Status::Writing };
    let page = Page { engine, setup: shared.clone(), form: Arc::new(Mutex::new(form)) };
    let options = Options { title: "Google".into(), size, least: size, resizable: false, ..Options::default() };
    let window = Window::new(&gfx, options, page)?;
    *lock(&shared.open) = Some(Some(window.handle()));
    window.show();
    run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_written_and_marked() {
        let (none, shift, ctrl) = (Mods::default(), Mods { shift: true, ..Mods::default() }, Mods { ctrl: true, ..Mods::default() });
        let mut l = Line::new("bo\u{e4}t\n");
        assert_eq!(l.text(), "bo\u{e4}t");
        l.key(Key::Left, none);
        l.key(Key::Left, shift);
        assert_eq!(l.marked(), (2, 3));
        l.key(Key::Char('a'), none);
        assert_eq!(l.text(), "boat");
        l.key(Key::Delete, none);
        l.key(Key::Delete, none);
        l.key(Key::Backspace, none);
        assert_eq!((l.text().as_str(), l.caret), ("bo", 2));
        l.key(Key::Char('a'), ctrl);
        l.insert(&"x".repeat(600));
        assert_eq!(l.text().len(), MOST);
        assert!(!l.key(Key::Char('z'), ctrl) && !l.key(Key::Tab, none));
    }

    #[test]
    fn the_file_of_google_fills_both_fields() {
        let mut f = Form { id: Line::default(), secret: Line::default(), status: Status::Writing };
        f.paste(&Do::Secret, " made-up \r\n");
        assert_eq!((f.id.text().as_str(), f.secret.text().as_str()), ("", "made-up"));
        f.paste(&Do::Secret, r#"{"installed":{"client_id":"1-a.apps.googleusercontent.com","client_secret":"other"}}"#);
        assert_eq!((f.id.text().as_str(), f.secret.text().as_str()), ("1-a.apps.googleusercontent.com", "other"));
    }
}
