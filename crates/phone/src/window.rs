//! The one window: the address of the phone, then the code that has to be the same on both.

use crate::engine::Engine;
use crate::lock;
use crate::pair::{pair, No, PATIENCE};
use crate::tls::Wire;
use mantel_kit::compose::{Align, Gfx};
use mantel_kit::shapes::{rect, Rect};
use mantel_kit::window::{prepare_process, run, App, Handle, Options, Window};
use mantel_kit::{system, Act, Button, Field, Height, Id, Ink, Key, Line, Mods, Space, State, Tokens, Tone, Type, Ui, Value};
use mantel_protocol::Look;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, PostQuitMessage, SetForegroundWindow, WM_THEMECHANGED};

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Address,
    Go,
    Same,
    Different,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Writing,
    Looking,
    /// Is it the same as on the phone?
    Compare(String),
    /// Said here, not yet on the phone.
    Said(String),
    Wrong(&'static str),
}

/// What is in the window, without the window.
pub struct Form {
    pub address: Line,
    pub step: Step,
}

impl Form {
    pub fn view(&self, ui: &mut Ui<Do>, area: Rect) {
        let t = *ui.t;
        let (edge, gap, tight) = (t.space(Space::Edge), t.space(Space::Gap), t.space(Space::Tight));
        let mut a = rect(area.x + edge, area.y + tight, area.w - 2.0 * edge, area.h - tight - edge);
        let mut line = a.cut_bottom(t.height(Height::Control));
        a.cut_bottom(gap);
        if let Step::Compare(code) | Step::Said(code) = &self.step {
            let said = matches!(self.step, Step::Said(_));
            ui.paragraph(&mut a, if said { "Now on the phone" } else { "Is this the code on the phone?" }, Type::Body, Ink::Text);
            // In two halves it is easier to compare.
            ui.text_as(a, &format!("{} {}", &code[..3], &code[3..]), Type::Display, Ink::Text, Align::Center);
            if !said {
                let same = Button::primary("Same");
                ui.button("same", line.cut_right(ui.button_width(&same)), same, Do::Same);
                line.cut_right(tight);
            }
            let other = Button::new(if said { "Cancel" } else { "Not the same" });
            return ui.button("different", line.cut_right(ui.button_width(&other)), other, Do::Different);
        }
        let looking = self.step == Step::Looking;
        let text = self.address.text();
        let field = Field { label: "Address on the phone", text: &text, caret: self.address.caret(), select: Some(self.address.marked()), disabled: looking, ..Field::default() };
        ui.field("address", a.cut_top(t.height(Height::Field)), field, Do::Address);
        a.cut_top(gap);
        if let Step::Wrong(why) = self.step {
            ui.note(&mut a, Tone::Bad, why);
        }
        let go = Button::primary(if looking { "Looking" } else { "Pair" }).disabled(looking);
        ui.button("go", line.cut_right(ui.button_width(&go)), go, Do::Go);
    }
}

pub fn size(text_scale: f32) -> (f32, f32) {
    let k = text_scale - 1.0;
    (380.0 * (1.0 + k * 0.5), 216.0 * (1.0 + k * 0.7))
}

/// The pairing that is under way.
#[derive(Default)]
struct Under {
    wire: Option<Arc<Wire>>,
    say: Option<Sender<bool>>,
    /// The window is closed, so nobody can say anything any more.
    gone: bool,
}

struct Page {
    engine: Arc<Engine>,
    shared: Arc<Shared>,
    form: Arc<Mutex<Form>>,
    under: Arc<Mutex<Under>>,
}

impl App for Page {
    type Action = Do;
    fn view(&mut self, ui: &mut Ui<Do>, area: Rect) {
        lock(&self.form).view(ui, area);
    }
    fn act(&mut self, act: Act<Do>, st: &mut State, window: Handle) {
        match (&act.action, act.value) {
            (Do::Address, Some(Value::Letter(at, mark))) => lock(&self.form).address.go(at, mark),
            (Do::Address, Some(Value::Text(text))) => lock(&self.form).address = Line::new(&text),
            (Do::Address, _) => {}
            (Do::Go, _) => self.go(st, window),
            (Do::Same, _) => self.say(true),
            (Do::Different, _) => {
                self.say(false);
                // Said already, and the phone has not answered.
                self.stop();
            }
        }
    }
    fn key(&mut self, key: Key, m: Mods, st: &mut State, window: Handle) -> bool {
        // Not from anywhere: Enter must not agree to a code that nobody has looked at.
        if st.focus() != Some(Id::from("address")) || !matches!(lock(&self.form).step, Step::Writing | Step::Wrong(_)) {
            return false;
        }
        match key {
            Key::Enter => self.go(st, window),
            Key::Char('v') if m.ctrl => {
                let Some(text) = window.copied() else { return false };
                lock(&self.form).address.insert(text.trim());
            }
            _ => return lock(&self.form).address.key(key, m),
        }
        true
    }
    fn tokens(&self, from_windows: Tokens) -> Tokens {
        let look = *lock(&self.shared.look);
        look.and_then(|l| Some(system::System::new().ok()?.looks().like(&l).tokens())).unwrap_or(from_windows)
    }
    fn close(&mut self) -> bool {
        lock(&self.under).gone = true;
        self.say(false);
        self.stop();
        true
    }
    fn closed(&mut self) {
        // SAFETY: ends the loop of this thread, which has no other window.
        unsafe { PostQuitMessage(0) };
    }
}

impl Page {
    fn say(&self, same: bool) {
        let Some(to) = lock(&self.under).say.take() else { return };
        let mut form = lock(&self.form);
        if let (true, Step::Compare(code)) = (same, &form.step) {
            form.step = Step::Said(code.clone());
        }
        let _ = to.send(same);
    }
    fn stop(&self) {
        if let (Some(w), Step::Said(_) | Step::Looking) = (&lock(&self.under).wire, &lock(&self.form).step) {
            w.close();
        }
    }
    fn go(&self, st: &mut State, window: Handle) {
        let mut form = lock(&self.form);
        if !matches!(form.step, Step::Writing | Step::Wrong(_)) {
            return;
        }
        let address = form.address.text();
        form.step = Step::Looking;
        drop(form);
        st.set_focus("address", false);
        let (engine, form, under) = (self.engine.clone(), self.form.clone(), self.under.clone());
        std::thread::spawn(move || {
            let (us, name) = engine.identity();
            let (say, said) = channel();
            let opened = |w| {
                let mut u = lock(&under);
                // Without the sender the question below is answered with no.
                (u.wire, u.say) = (Some(w), (!u.gone).then_some(say));
            };
            let result = pair(&us, &name, &address, opened, |code, _| {
                lock(&form).step = Step::Compare(code.into());
                window.repaint();
                said.recv_timeout(PATIENCE).unwrap_or(false)
            });
            {
                let mut u = lock(&under);
                (u.wire, u.say) = (None, None);
            }
            match result.and_then(|f| engine.paired(f).map_err(|_| No::Broken)) {
                Ok(()) => window.close(),
                Err(no) => {
                    lock(&form).step = Step::Wrong(no.text());
                    window.repaint();
                }
            }
        });
    }
}

#[derive(Default)]
struct Shared {
    look: Mutex<Option<Look>>,
    /// The window, while there is one. Without a handle it is just being made.
    open: Mutex<Option<Option<Handle>>>,
}

pub struct Pairing {
    engine: Arc<Engine>,
    shared: Arc<Shared>,
}

impl Pairing {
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
    let _drawing = system::prepare_thread()?;
    let gfx = Gfx::new()?;
    let size = size(system::System::new()?.looks().text_scale);
    let form = Form { address: Line::default(), step: Step::Writing };
    let page = Page { engine, shared: shared.clone(), form: Arc::new(Mutex::new(form)), under: Arc::default() };
    let options = Options { title: "Pair a phone".into(), size, least: size, resizable: false, ..Options::default() };
    let window = Window::new(&gfx, options, page)?;
    *lock(&shared.open) = Some(Some(window.handle()));
    window.show();
    run()
}
