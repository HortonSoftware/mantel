//! Shows the [`Scene`] of a drag. Each screen has a window for it right below the one in hand, so that nothing of it lies over what the
//! person holds. Only the spot to let go of a window so that it floats lies above all, or the one in hand would hide it. A new window
//! that gets its place has a window for its shape as well, for half a second. They all let every click through, never become active, and
//! are on no picture of the screen. They have a thread of their own, so that drawing never holds up the desk, and neither does looking for icons.
use crate::engine::Id;
use crate::geom::Rect;
use crate::icons;
use crate::scene::{Arrival, On, Out, Role, Scene, Spot};
use crate::stage::{Pill, Skin, Stage, ARRIVAL, ICON, MARGIN};
use mantel_kit::compose::{Bitmap, Gfx};
use mantel_kit::system::{prepare_thread, System};
use mantel_protocol::look::Look;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::ContainerVisual;
use windows::UI::Composition::Desktop::DesktopWindowTarget;

/// The windows below the one in hand.
pub const CLASS: &str = "Mantel.Tiling.Preview";
/// Those above everything.
pub const ABOVE: &str = "Mantel.Tiling.Above";
/// More at once would be a firework.
const MOST: usize = 4;

/// The place of the window in hand alone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub place: Rect,
    /// Without the bar.
    pub work: Rect,
    pub scale: f32,
    pub below: Id,
}
enum Ask {
    /// The bar looks like this now. Before a drag, and before windows arrive.
    Look(Option<Look>),
    Scene(Option<Scene>),
    Arrive(Arrival),
    End,
}

pub struct Bubble {
    to: Sender<Ask>,
    /// 0 until it listens. Then it looks once by itself.
    thread: Arc<AtomicU32>,
}
impl Bubble {
    pub fn start() -> Bubble {
        let ((to, asks), thread) = (channel(), Arc::<AtomicU32>::default());
        let t = thread.clone();
        // Without it nothing is shown, and all else goes on.
        let _ = std::thread::Builder::new().name("mantel preview".into()).spawn(move || run(&asks, &t));
        Bubble { to, thread }
    }
    fn ask(&self, a: Ask) {
        let t = if self.to.send(a).is_ok() { self.thread.load(SeqCst) } else { 0 };
        if t != 0 {
            // SAFETY: no pointers.
            let _ = unsafe { PostThreadMessageW(t, WM_APP, WPARAM(0), LPARAM(0)) };
        }
    }
    pub fn look(&self, bar: Option<Look>) {
        self.ask(Ask::Look(bar));
    }
    /// None: the drag is over, or there is nothing to say.
    pub fn scene(&self, s: Option<Scene>) {
        self.ask(Ask::Scene(s));
    }
    /// A new window was put into its place just now. Whoever calls this knows that no program covers the screen.
    pub fn arrive(&self, a: Arrival) {
        self.ask(Ask::Arrive(a));
    }
    /// For the window in hand, and on another screen for the one that it changes places with.
    pub fn show(&self, s: [Option<Shown>; 2]) {
        let below = s.iter().flatten().next().map(|s| s.below);
        let on = s.iter().zip([Role::Hand, Role::Moves]).filter_map(|(s, role)| {
            let s = s.as_ref()?;
            let id = if role == Role::Hand { s.below } else { 0 };
            Some(On { work: s.work, scale: s.scale, spots: vec![Spot { id, place: s.place, role }], hints: vec![], out: None })
        });
        self.scene(below.map(|below| Scene { below, on: on.collect() }));
    }
}
impl Drop for Bubble {
    fn drop(&mut self) {
        self.ask(Ask::End);
    }
}

fn run(asks: &Receiver<Ask>, thread: &AtomicU32) -> Option<()> {
    let _drawing = prepare_thread().ok()?;
    let mut all = All { gfx: Gfx::new().ok()?, system: System::new().ok()?, bar: None, sheets: vec![], pill: None, coming: vec![], icons: HashMap::new() };
    let mut m = MSG::default();
    // SAFETY: the message lives through every call.
    unsafe {
        let _ = PeekMessageW(&mut m, None, WM_APP, WM_APP, PM_NOREMOVE);
        thread.store(GetCurrentThreadId(), SeqCst);
        loop {
            let mut scene = None;
            for a in asks.try_iter() {
                match a {
                    Ask::Look(look) => {
                        all.bar = look;
                        // Programs change theirs, and Windows gives the number of a window to another one.
                        all.icons.clear();
                    }
                    // Only the last one counts.
                    Ask::Scene(s) => scene = Some(s),
                    Ask::Arrive(a) => all.arrive(&a),
                    Ask::End => return Some(()),
                }
            }
            if let Some(s) = scene {
                all.scene(s);
            }
            // One at a time, so that a drag that goes on meanwhile is followed.
            let more = all.icon();
            loop {
                if more {
                    if !PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                        break;
                    }
                } else if GetMessageW(&mut m, None, 0, 0).0 <= 0 {
                    return Some(());
                }
                if m.message == WM_TIMER && all.over(m.hwnd) {
                    continue;
                }
                if m.message == WM_APP && m.hwnd.is_invalid() {
                    break;
                }
                DispatchMessageW(&m);
            }
        }
    }
}

/// What one screen shows during a drag.
struct Sheet {
    view: View,
    /// None: nothing is to be seen, and it can be had for any screen.
    stage: Option<(Stage, Rect, f32)>,
    /// False while it fades.
    on: bool,
    time: Duration,
}
struct All {
    gfx: Rc<Gfx>,
    system: System,
    bar: Option<Look>,
    sheets: Vec<Sheet>,
    /// With the place it is for. It fades if the last one is false.
    pill: Option<(View, Pill, Rect, bool)>,
    coming: Vec<(View, Stage)>,
    /// Those that were looked for, also in vain.
    icons: HashMap<Id, Option<Rc<Bitmap>>>,
}
impl All {
    /// Colours are asked for whenever something new is drawn.
    fn skin(&self) -> Skin {
        let looks = self.system.looks_with(self.bar.as_ref());
        Skin::new(&looks.tokens(), looks.glass)
    }
    /// A picture that fails is one that is missing, and no more.
    fn scene(&mut self, s: Option<Scene>) {
        let below = s.as_ref().map_or(0, |s| s.below);
        let on = s.map(|s| s.on).unwrap_or_default();
        let seen: Vec<&On> = on.iter().filter(|o| !o.spots.is_empty() || !o.hints.is_empty()).collect();
        let same = |s: &Sheet, o: &On| s.stage.as_ref().is_some_and(|s| (s.1, s.2) == (o.work, o.scale));
        // First those that go, so that what they have is free.
        for i in 0..self.sheets.len() {
            if self.sheets[i].on && !seen.iter().any(|o| same(&self.sheets[i], o)) {
                let _ = self.sheets[i].hide();
            }
        }
        for o in seen {
            let i = self.sheets.iter().position(|s| same(s, o)).or_else(|| self.sheets.iter().position(|s| s.stage.is_none()));
            let i = match i {
                Some(i) => i,
                None => {
                    let Ok(view) = View::new(&self.gfx, CLASS) else { continue };
                    self.sheets.push(Sheet { view, stage: None, on: false, time: Duration::ZERO });
                    self.sheets.len() - 1
                }
            };
            let _ = self.on_sheet(i, o, below);
        }
        let out = on.iter().find_map(|o| Some((o.out?, o.scale)));
        let _ = self.out(out);
        self.known();
    }
    fn on_sheet(&mut self, i: usize, o: &On, below: Id) -> Result<()> {
        if self.sheets[i].stage.is_none() {
            let skin = self.skin();
            let stage = Stage::new(&self.gfx, skin, o.work, o.scale)?;
            self.sheets[i].view.set(&stage.root)?;
            self.sheets[i].time = skin.time;
            self.sheets[i].stage = Some((stage, o.work, o.scale));
        }
        let s = &mut self.sheets[i];
        if let Some((stage, ..)) = &mut s.stage {
            stage.set(Some(o), &place)?;
        }
        if !s.on {
            // One pixel less than a whole screen, or Windows could take it for a program that covers one.
            s.view.show(Rect { h: o.work.h - 1, ..o.work }, HWND(below as _))?;
            s.on = true;
        }
        Ok(())
    }
    fn out(&mut self, o: Option<(Out, f32)>) -> Result<()> {
        let Some((o, scale)) = o else {
            if let Some((view, pill, _, on)) = self.pill.as_mut().filter(|p| p.3) {
                *on = false;
                pill.show(false)?;
                view.end_in(pill.time());
            }
            return Ok(());
        };
        // It does not glide to another screen.
        if self.pill.as_ref().is_none_or(|p| p.2 != o.place) {
            let pill = Pill::new(&self.gfx, &self.skin(), (o.place.w as f32, o.place.h as f32), scale)?;
            let view = match self.pill.take() {
                Some(p) => p.0,
                None => View::new(&self.gfx, ABOVE)?,
            };
            view.set(&pill.root)?;
            self.pill = Some((view, pill, o.place, false));
        }
        if let Some((view, pill, place, on)) = &mut self.pill {
            if !*on {
                view.show(place.inset(-(MARGIN * scale).round() as i32), HWND_TOPMOST)?;
                pill.show(true)?;
                *on = true;
            }
            pill.hot(o.hot)?;
        }
        Ok(())
    }
    fn arrive(&mut self, a: &Arrival) {
        let skin = self.skin();
        // One that was opened where it belongs has nothing to tell.
        let near = [a.from.x - a.to.x, a.from.y - a.to.y, a.from.w - a.to.w, a.from.h - a.to.h].iter().all(|d| d.abs() < 8);
        if near || skin.time.is_zero() || self.coming.len() >= MOST {
            return;
        }
        let made = || -> Result<(View, Stage)> {
            let (view, mut stage) = (View::new(&self.gfx, ABOVE)?, Stage::new(&self.gfx, skin, a.work, a.scale)?);
            view.set(&stage.root)?;
            stage.arrive(a)?;
            view.show(Rect { h: a.work.h - 1, ..a.work }, HWND_TOPMOST)?;
            view.end_in(ARRIVAL);
            Ok((view, stage))
        };
        if let Ok(c) = made() {
            self.coming.push(c);
            self.icons.remove(&a.id);
        }
    }

    fn stages(&mut self) -> impl Iterator<Item = &mut Stage> {
        let sheets = self.sheets.iter_mut().filter(|s| s.on).filter_map(|s| s.stage.as_mut()).map(|s| &mut s.0);
        self.coming.iter_mut().map(|c| &mut c.1).chain(sheets)
    }
    /// Gives those that are known already.
    fn known(&mut self) {
        let icons = std::mem::take(&mut self.icons);
        for s in self.stages() {
            for id in s.wants() {
                if let Some(Some(b)) = icons.get(&id) {
                    let _ = s.icon(id, b);
                }
            }
        }
        self.icons = icons;
    }
    /// Looks for the next icon. False: there is none to look for.
    fn icon(&mut self) -> bool {
        let wanted: Vec<Id> = self.stages().flat_map(|s| s.wants()).collect();
        let Some(id) = wanted.into_iter().find(|id| !self.icons.contains_key(id)) else { return false };
        let scale = self.stages().map(|s| s.scale()).fold(1.0, f32::max);
        let b = icons::find(id, (ICON * scale).round() as u32);
        self.icons.insert(id, b);
        self.known();
        true
    }
    /// The time of a window has come. False: it is none of ours.
    fn over(&mut self, w: HWND) -> bool {
        if let Some(i) = self.coming.iter().position(|c| c.0.window == w) {
            self.coming.remove(i);
        } else if let Some(s) = self.sheets.iter_mut().find(|s| s.view.window == w) {
            s.view.still();
            s.end();
        } else if let Some(p) = self.pill.as_ref().filter(|p| p.0.window == w) {
            p.0.still();
            // It may be back by now.
            if !p.3 {
                self.pill = None;
            }
        } else {
            return false;
        }
        true
    }
}
impl Sheet {
    fn hide(&mut self) -> Result<()> {
        self.on = false;
        if self.time.is_zero() {
            self.end();
            return Ok(());
        }
        self.view.end_in(self.time);
        self.stage.as_mut().map_or(Ok(()), |s| s.0.set(None, &|_| None))
    }
    /// It has faded.
    fn end(&mut self) {
        if !self.on {
            self.view.hide();
            self.stage = None;
        }
    }
}

/// Where a window is just now, if one can see it. Its program is not asked.
fn place(id: Id) -> Option<Rect> {
    let (w, mut r) = (HWND(id as _), RECT::default());
    // SAFETY: the rectangle is as large as is said.
    unsafe {
        if IsIconic(w).as_bool() {
            return None;
        }
        DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), size_of_val(&r) as u32).ok()?;
    }
    Some(Rect { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top }).filter(|r| r.w > 0 && r.h > 0)
}

/// A window that is nothing but what is drawn in it.
struct View {
    window: HWND,
    target: DesktopWindowTarget,
}
impl View {
    fn new(gfx: &Gfx, class: &str) -> Result<View> {
        // SAFETY: the window belongs to this thread, and goes with the view.
        unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            let name = HSTRING::from(class);
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance, lpszClassName: PCWSTR(name.as_ptr()), ..Default::default() });
            let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let window = CreateWindowExW(ex, &name, None, WS_POPUP, 0, 0, 0, 0, None, None, Some(instance), None)?;
            let made = gfx.compositor.cast::<ICompositorDesktopInterop>().and_then(|c| c.CreateDesktopWindowTarget(window, false));
            let target = made.inspect_err(|_| drop(DestroyWindow(window)))?;
            let _ = SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA);
            let _ = SetWindowDisplayAffinity(window, WDA_EXCLUDEFROMCAPTURE);
            let yes = BOOL::from(true);
            for a in [DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_EXCLUDED_FROM_PEEK] {
                let _ = DwmSetWindowAttribute(window, a, (&raw const yes).cast(), size_of_val(&yes) as u32);
            }
            Ok(View { window, target })
        }
    }
    fn set(&self, root: &ContainerVisual) -> Result<()> {
        self.target.SetRoot(root)
    }
    fn show(&self, r: Rect, below: HWND) -> Result<()> {
        self.still();
        // SAFETY: no pointers.
        unsafe { SetWindowPos(self.window, Some(below), r.x, r.y, r.w, r.h, SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER) }
    }
    /// The time is no longer waited for.
    fn still(&self) {
        // SAFETY: the window is ours.
        let _ = unsafe { KillTimer(Some(self.window), 1) };
    }
    fn hide(&self) {
        // SAFETY: no pointers.
        let _ = unsafe { ShowWindow(self.window, SW_HIDE) };
    }
    fn end_in(&self, t: Duration) {
        // SAFETY: the window is ours.
        unsafe { SetTimer(Some(self.window), 1, t.as_millis() as u32, None) };
    }
}
impl Drop for View {
    fn drop(&mut self) {
        // SAFETY: it is ours, and of this thread.
        let _ = unsafe { DestroyWindow(self.window) };
    }
}

unsafe extern "system" fn proc(w: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        // SAFETY: as it came.
        _ => unsafe { DefWindowProcW(w, m, wp, lp) },
    }
}
