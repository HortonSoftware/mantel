//! The window. It shows what can be done now, and each thing is done only when the person asks for it here.
use crate::package::{version, Package};
use crate::places::Places;
use crate::remove::{remove, Also};
use crate::takeover::{self, App as Other};
use crate::{files, folder, repair, Repaired, Result};
use mantel_kit::compose::Gfx;
use mantel_kit::shapes::{rect, Rect};
use mantel_kit::system::prepare_thread;
use mantel_kit::window::{prepare_process, run, App, Handle, Options, Window};
use mantel_kit::{Act, Button, Height, Ink, Level, Space, State, Tone, Type, Ui, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use windows::Win32::UI::WindowsAndMessaging::PostQuitMessage;

pub const SIZE: (f32, f32) = (440.0, 520.0);
pub const LEAST: (f32, f32) = (380.0, 320.0);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    Install,
    Smooth,
    Toru,
    Take,
    Back,
    Settings,
    Files,
    /// Asks first.
    Remove,
    Sure,
}

/// How things are.
#[derive(Clone, Debug, Default)]
pub struct Now {
    pub installed: Option<String>,
    /// The package that this program lies in.
    pub here: Option<String>,
    pub smooth: bool,
    pub toru: bool,
    /// Also those that should be back and are not yet, because going back can be tried again.
    pub taken: Vec<Other>,
}
impl Now {
    fn read(p: &Places, beside: &std::path::Path) -> Now {
        let own = std::fs::canonicalize(beside).ok() == std::fs::canonicalize(p.package()).ok();
        Now {
            installed: folder::installed(p),
            here: Package::read(beside).ok().filter(|_| !own).map(|l| l.version),
            smooth: Other::Smooth.there(p),
            toru: Other::Toru.there(p),
            taken: takeover::booked(p),
        }
    }
}

/// What the thread that does the work tells the window.
#[derive(Default)]
pub struct Work {
    pub busy: Option<String>,
    pub said: Option<(bool, String)>,
    pub over: bool,
    window: Handle,
}

pub struct Page {
    pub now: Now,
    pub work: Arc<Mutex<Work>>,
    pub smooth: bool,
    pub toru: bool,
    pub also: Also,
    pub sure: bool,
    /// Nothing for pictures.
    real: Option<(Arc<Places>, PathBuf)>,
}

fn lock(w: &Mutex<Work>) -> MutexGuard<'_, Work> {
    w.lock().unwrap_or_else(|e| e.into_inner())
}

impl Page {
    pub fn new(now: Now) -> Page {
        Page { now, work: Default::default(), smooth: true, toru: true, also: Also::default(), sure: false, real: None }
    }

    pub fn draw(&mut self, ui: &mut Ui<Do>, area: Rect) {
        let t = *ui.t;
        let (edge, gap, tight) = (t.space(Space::Edge), t.space(Space::Gap), t.space(Space::Tight));
        let (busy, said, over) = {
            let w = lock(&self.work);
            (w.busy.clone(), w.said.clone(), w.over)
        };
        if busy.is_none() {
            if let Some((p, beside)) = &self.real {
                self.now = Now::read(p, beside);
            }
        }
        let still = busy.is_some();
        let view = rect(area.x + edge, area.y, area.w - edge - 2.0, area.h - edge);
        let w = area.w - 2.0 * edge;
        ui.scroll("all", view, |ui| {
            let mut a = rect(0.0, 0.0, w, 1e5);
            let control = t.height(Height::Control);
            if let Some(b) = &busy {
                ui.text(a.cut_top(t.line(Type::Body)), b, Type::Body, Ink::Text);
                a.cut_top(tight);
                ui.progress("busy", a.cut_top(8.0), b, Level::Busy);
                a.cut_top(gap);
            } else if let Some((good, s)) = &said {
                ui.note(&mut a, if *good { Tone::Good } else { Tone::Bad }, s);
                a.cut_top(gap);
            }
            if over {
                return a.y;
            }
            // One line: a name, and what can be done about it.
            let line = |ui: &mut Ui<Do>, r: Rect, text: &str, b: Option<(Button, Do)>| {
                let mut r = r;
                if let Some((b, d)) = b {
                    let to = r.cut_right(ui.button_width(&b));
                    ui.button(format!("{d:?}").as_str(), to, b.disabled(still || b_off(d, self)), d);
                    r.cut_right(gap);
                }
                ui.text(rect(r.x + 4.0, r.y, r.w - 4.0, r.h), text, Type::Body, Ink::Text);
            };
            let toggle = |ui: &mut Ui<Do>, r: Rect, name: &str, on: bool, off: bool, d: Do| {
                ui.text(rect(r.x + 4.0, r.y, r.w - 4.0 - ui.switch_size().0, r.h), name, Type::Body, if off { Ink::Dim } else { Ink::Text });
                ui.switch(format!("{d:?}").as_str(), r, name, on && !off, off || still, d);
            };
            let rows = |n: f32| n * control + (n - 1.0) * tight + 2.0 * tight;

            let n = &self.now;
            let word = match (&n.installed, &n.here) {
                (_, None) => None,
                (None, Some(_)) => Some("Install".to_string()),
                (Some(i), Some(h)) if version(h) > version(i) => Some(format!("Update to {h}")),
                (Some(i), Some(h)) if i == h => Some("Install again".to_string()),
                _ => None,
            };
            let text = match (&n.installed, &n.here) {
                (Some(i), _) => format!("Version {i}"),
                (None, Some(h)) => format!("Version {h}, not installed"),
                (None, None) => "Not installed".into(),
            };
            let mut c = ui.section(&mut a, "Mantel", rows(1.0)).inset(tight, tight);
            let b = word.as_ref().map(|w| (if n.installed.as_ref() == n.here.as_ref() { Button::new(w) } else { Button::primary(w) }, Do::Install));
            line(ui, c.cut_top(control), &text, b);
            if n.installed.is_none() {
                return a.y;
            }

            let (smooth, toru) = (n.smooth && !n.taken.contains(&Other::Smooth), n.toru && !n.taken.contains(&Other::Toru));
            if smooth || toru {
                let mut c = ui.section(&mut a, "Take the place of", rows(1.0 + smooth as u8 as f32 + toru as u8 as f32)).inset(tight, tight);
                if smooth {
                    toggle(ui, c.cut_top(control), "Smooth", self.smooth, false, Do::Smooth);
                    c.cut_top(tight);
                }
                if toru {
                    toggle(ui, c.cut_top(control), "Toru, with its pictures and clips", self.toru, smooth && !self.smooth, Do::Toru);
                    c.cut_top(tight);
                }
                line(ui, c.cut_top(control), "They stay installed", Some((Button::primary("Take over"), Do::Take)));
            }
            if !n.taken.is_empty() {
                let names: Vec<_> = n.taken.iter().map(|a| a.name()).collect();
                let mut c = ui.section(&mut a, "In the place of", rows(1.0)).inset(tight, tight);
                line(ui, c.cut_top(control), &names.join(" and "), Some((Button::new("Go back"), Do::Back)));
            }
            let mut c = ui.section(&mut a, "Remove Mantel", rows(3.0)).inset(tight, tight);
            toggle(ui, c.cut_top(control), "Delete settings and lists", self.also.settings, false, Do::Settings);
            c.cut_top(tight);
            toggle(ui, c.cut_top(control), "Delete pictures and recordings", self.also.files, false, Do::Files);
            c.cut_top(tight);
            let b = if self.sure { (Button::danger("Remove"), Do::Sure) } else { (Button::new("Remove\u{2026}"), Do::Remove) };
            line(ui, c.cut_top(control), if self.sure { "Remove it now?" } else { "" }, Some(b));
            a.y
        });
    }

    fn wanted(&self) -> Vec<Other> {
        let n = &self.now;
        let smooth = n.smooth && !n.taken.contains(&Other::Smooth);
        let toru = n.toru && !n.taken.contains(&Other::Toru);
        let mut v = vec![];
        if smooth && self.smooth {
            v.push(Other::Smooth);
        }
        // Beside Smooth there is no Mantel that could take pictures.
        if toru && self.toru && (!smooth || self.smooth) {
            v.push(Other::Toru);
        }
        v
    }

    pub fn done(&mut self, d: Do, value: Option<Value>) {
        if lock(&self.work).busy.is_some() {
            return;
        }
        if d != Do::Remove {
            self.sure = false;
        }
        match (d, value) {
            (Do::Smooth, Some(Value::On(on))) => self.smooth = on,
            (Do::Toru, Some(Value::On(on))) => self.toru = on,
            (Do::Settings, Some(Value::On(on))) => self.also.settings = on,
            (Do::Files, Some(Value::On(on))) => self.also.files = on,
            (Do::Remove, _) => self.sure = true,
            (Do::Install, _) => {
                let from = self.real.as_ref().map(|r| r.1.clone()).unwrap_or_default();
                self.begin(false, move |p, _| folder::install(p, &from, false));
            }
            (Do::Take, _) => {
                let which = self.wanted();
                self.begin(false, move |p, _| takeover::take(p, &which));
            }
            (Do::Back, _) => self.begin(false, |p, r| if r.back && !takeover::any(p) { Ok(String::new()) } else { takeover::back(p, &[]) }),
            (Do::Sure, _) => {
                let also = self.also;
                self.begin(true, move |p, _| remove(p, also));
            }
            _ => {}
        }
    }

    /// On a thread of its own, because the window goes on being there.
    fn begin(&mut self, last: bool, job: impl FnOnce(&Places, &Repaired) -> Result<String> + Send + 'static) {
        let Some((p, _)) = self.real.clone() else { return };
        let work = self.work.clone();
        {
            let mut w = lock(&work);
            (w.busy, w.said) = (Some("One moment".into()), None);
        }
        std::thread::spawn(move || {
            let go = || {
                let _one = files::claim(&p)?;
                let r = repair(&p)?;
                if r.removed {
                    return Ok((true, r.said.join(" ")));
                }
                let s = job(&p, &r)?;
                match r.wrong {
                    Some(e) if s.is_empty() => Err(e),
                    _ => Ok((last, if s.is_empty() { r.said.join(" ") } else { s })),
                }
            };
            let done = go();
            let mut w = lock(&work);
            w.busy = None;
            match done {
                Ok((over, s)) => (w.over, w.said) = (over, Some((true, s)).filter(|s| !s.1.is_empty())),
                Err(e) => w.said = Some((false, e)),
            }
            w.window.repaint();
        });
    }
}
fn b_off(d: Do, page: &Page) -> bool {
    d == Do::Take && page.wanted().is_empty()
}

impl App for Page {
    type Action = Do;
    fn view(&mut self, ui: &mut Ui<Do>, area: Rect) {
        self.draw(ui, area);
    }
    fn act(&mut self, act: Act<Do>, _: &mut State, _: Handle) {
        self.done(act.action, act.value);
    }
    /// Half of it done is worse than a window that waits.
    fn close(&mut self) -> bool {
        lock(&self.work).busy.is_none()
    }
    fn closed(&mut self) {
        // SAFETY: ends the loop of this thread.
        unsafe { PostQuitMessage(0) }
    }
}

pub fn open(mut p: Places, beside: PathBuf) -> Result<()> {
    let mut page = Page::new(Now::default());
    let work = page.work.clone();
    let hears = work.clone();
    p.say = Box::new(move |s| {
        let mut w = lock(&hears);
        if w.busy.is_some() {
            w.busy = Some(s.into());
            w.window.repaint();
        }
    });
    let p = Arc::new(p);
    page.real = Some((p.clone(), beside));
    // What was interrupted is put right before anything is offered.
    if ["swap.json", "taken.json", "remove.json"].iter().any(|n| p.home().join(n).is_file()) {
        page.begin(false, |_, _| Ok(String::new()));
    }
    prepare_process();
    let show = || -> windows::core::Result<()> {
        let _drawing = prepare_thread()?;
        let gfx = Gfx::new()?;
        let window = Window::new(&gfx, Options { title: "Mantel Setup".into(), size: SIZE, least: LEAST, ..Options::default() }, page)?;
        lock(&work).window = window.handle();
        window.show();
        run()
    };
    show().map_err(|e| format!("The window could not be opened: {}", e.message()))
}
