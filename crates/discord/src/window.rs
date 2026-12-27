//! The one window: the client ID and secret of the application, the way into Discord, and out again.

use crate::engine::{Do as Ask, Engine, Phase};
use crate::lock;
use crate::module::open_page;
use crate::sign::{Client, Why, REDIRECT};
use mantel_kit::compose::Gfx;
use mantel_kit::shapes::{rect, Rect};
use mantel_kit::window::{prepare_process, run, App, Handle, Options, Window};
use mantel_kit::{system, Act, Button, Field, Height, Id, Key, Line, Mods, Space, State, Tone, Ui, Value};
use mantel_protocol::{Look, Value as ProtocolValue};
use std::sync::{Arc, Mutex};
use windows::core::Error;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HWND};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::WindowsAndMessaging::{PostQuitMessage, SetForegroundWindow};

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Id,
    Secret,
    Page,
    Redirect,
    Go,
    Cancel,
    Out,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Writing,
    /// The person is asked in Discord.
    Away,
    Wrong(&'static str),
    /// Signed in when the window opened. Then there is nothing to fill in.
    In,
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
        let mut line = a.cut_bottom(t.height(Height::Control));
        if self.status == Status::In {
            ui.note(&mut a, Tone::Good, "Signed in");
            let out = Button::danger("Sign out");
            ui.button("out", line.cut_right(ui.button_width(&out)), out, Do::Out);
            return;
        }
        let away = self.status == Status::Away;
        let h = t.height(Height::Field);
        for (name, label, line, action) in [("id", "Client ID", &self.id, Do::Id), ("secret", "Client secret", &self.secret, Do::Secret)] {
            let text = line.text();
            let field = Field { label, text: &text, caret: line.caret(), select: Some(line.marked()), secret: action == Do::Secret, disabled: away, ..Field::default() };
            ui.field(name, a.cut_top(h), field, action);
            a.cut_top(gap);
        }
        match self.status {
            Status::Wrong(why) => ui.note(&mut a, Tone::Bad, why),
            Status::Away => ui.note(&mut a, Tone::Neutral, "Click Authorize in Discord"),
            _ => {}
        }
        let (go, action) = if away { (Button::new("Cancel"), Do::Cancel) } else { (Button::primary("Sign in"), Do::Go) };
        ui.button("go", line.cut_right(ui.button_width(&go)), go, action);
        let page = Button::new("Applications").glyph("open");
        ui.button("page", line.cut_left(ui.button_width(&page)), page, Do::Page);
        line.cut_left(tight);
        let redirect = Button::new("Copy redirect").glyph("copy");
        ui.button("redirect", line.cut_left(ui.button_width(&redirect)), redirect, Do::Redirect);
    }

    fn line(&mut self, which: &Do) -> &mut Line {
        match which {
            Do::Secret => &mut self.secret,
            _ => &mut self.id,
        }
    }
}

pub fn size(text_scale: f32, status: Status) -> (f32, f32) {
    let k = text_scale - 1.0;
    let high = if status == Status::In { 150.0 } else { 256.0 };
    (460.0 * (1.0 + k * 0.75), high * (1.0 + k * 0.7))
}

struct Page {
    engine: Arc<Engine>,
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
            (Do::Page, _) => drop(open_page()),
            (Do::Redirect, _) => drop(copy(window.hwnd(), REDIRECT)),
            (Do::Cancel, _) => self.engine.cancel_sign_in(),
            (Do::Out, _) => {
                // What went wrong at Discord does not keep anybody signed in here.
                self.engine.ask(Ask::SignOut(false), |_| ());
                window.close();
            }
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
                let Some(text) = window.copied() else { return false };
                lock(&self.form).line(&which).insert(text.trim());
            }
            _ => return lock(&self.form).line(&which).key(key, m),
        }
        true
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
        // The secret that is kept will do, unless Discord does not know it.
        let s = self.engine.state();
        let kept = s.phase != Phase::BadClient && s.client_id.as_deref() == Some(form.id.text().trim()) && form.secret.text().trim().is_empty();
        let client = match Client::new(&form.id.text(), &form.secret.text()) {
            _ if kept => None,
            Ok(c) => Some(c),
            Err(why) => {
                form.status = Status::Wrong(why);
                st.set_focus("id", false);
                return;
            }
        };
        form.status = Status::Away;
        let (engine, form) = (self.engine.clone(), self.form.clone());
        std::thread::spawn(move || {
            let r = client.map_or(Ok(ProtocolValue::Null), |c| engine.ask_and_wait(Ask::SetClient(c))).and_then(|_| engine.ask_and_wait(Ask::SignIn));
            match r {
                Ok(_) => {
                    lock(&form).status = Status::In;
                    window.close();
                }
                Err(why) => {
                    lock(&form).status = if why == Why::Cancelled { Status::Writing } else { Status::Wrong(why.text()) };
                    window.repaint();
                }
            }
        });
    }
}

/// Puts a text into the clipboard, because the person clicked on it.
fn copy(owner: HWND, text: &str) -> windows::core::Result<()> {
    let bytes: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    // SAFETY: the memory is as large as what is written, and belongs to the clipboard once that has taken it.
    unsafe {
        OpenClipboard(Some(owner))?;
        let done = EmptyClipboard().and_then(|()| {
            let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
            let to = GlobalLock(h) as *mut u8;
            if to.is_null() {
                let _ = GlobalFree(Some(h));
                return Err(Error::from_thread());
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
            let _ = GlobalUnlock(h);
            SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(h.0))).map(drop).inspect_err(|_| {
                let _ = GlobalFree(Some(h));
            })
        });
        let _ = CloseClipboard();
        done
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
            w.look(look);
        }
    }
    /// Shows the window, or brings the one that is there to the front.
    pub fn open(&self) {
        let mut open = lock(&self.shared.open);
        if let Some(there) = *open {
            if let Some(w) = there {
                // SAFETY: a window that is gone needs nothing.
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
    let _drawing = system::prepare_thread()?;
    let gfx = Gfx::new()?;
    let s = engine.state();
    let status = match s.phase {
        Phase::In => Status::In,
        Phase::NoClient | Phase::SignedOut => Status::Writing,
        Phase::Expired => Status::Wrong(Why::Expired.text()),
        Phase::BadClient => Status::Wrong(Why::BadClient.text()),
        Phase::Closed => Status::Wrong(Why::Closed.text()),
    };
    // The secret is not shown again, not even as dots.
    let form = Form { id: Line::new(&s.client_id.unwrap_or_default()), secret: Line::default(), status };
    let page = Page { engine, form: Arc::new(Mutex::new(form)) };
    let size = size(system::System::new()?.looks().text_scale, status);
    let look = *lock(&shared.look);
    let window = Window::new(&gfx, Options { title: "Discord".into(), size, least: size, resizable: false, look, ..Options::default() }, page)?;
    *lock(&shared.open) = Some(Some(window.handle()));
    // It may have changed since.
    window.handle().look(*lock(&shared.look));
    window.show();
    run()
}
