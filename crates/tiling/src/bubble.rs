//! The place that a dragged window will have, as a shape of tinted glass. It lies right below that window, lets every click through, never
//! becomes active, and is on no picture of the screen. If two windows change places between screens, there is a second one for the other.
//! They have a thread of their own, so that drawing never holds up the desk.
use crate::engine::Id;
use crate::geom::Rect;
use mantel_kit::compose::{self, Backdrop, Gfx, Glass, GlassStyle, Painter};
use mantel_kit::motion::Spring;
use mantel_kit::shapes::color::{Color, Palette};
use mantel_kit::system::{prepare_thread, System};
use mantel_kit::{Corner, Move, Tokens};
use mantel_protocol::look::Look;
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
use windows::UI::Composition::Desktop::DesktopWindowTarget;

pub const CLASS: &str = "Mantel.Tiling.Preview";

/// How it looks. Whoever drags wants to see what lies below, so there is only a tint and no blur.
#[derive(Clone, Copy, Debug)]
pub struct Skin {
    palette: Palette,
    line: Color,
    /// Before scaling, as the corner.
    width: f32,
    corner: f32,
    glide: Option<Spring>,
    time: Duration,
}
impl Skin {
    /// `glass`: "Transparency effects" is on.
    pub fn new(t: &Tokens, glass: bool) -> Skin {
        let (dark, c) = (t.palette.dark, t.palette.accent);
        let (fill, line, width) = match t.contrast {
            Some(c) => ((c.highlight.alpha(0.3), c.highlight.alpha(0.3)), c.highlight, 3.0),
            None => {
                let more = if glass { 0.0 } else { 0.2 };
                let light = c.mix(Color::WHITE, if dark { 0.45 } else { 0.6 });
                ((light.alpha(0.42 + more), c.alpha(0.26 + more)), c.mix(Color::WHITE, if dark { 0.35 } else { 0.0 }).alpha(0.95), 2.0)
            }
        };
        let palette = Palette { tint: fill, rim: line.alpha(0.0), ..t.palette };
        Skin { palette, line, width, corner: t.corner(Corner::Card), glide: t.spring(Move::Glide), time: t.time(Move::Popup) }
    }
    /// The same in a picture.
    pub fn draw(&self, p: &Painter, r: mantel_kit::shapes::Rect) {
        let i = self.width / 2.0;
        p.fill_gradient(r, self.corner, &[(0.0, self.palette.tint.0), (1.0, self.palette.tint.1)], false);
        p.stroke(r.inset(i, i), self.corner - i, self.width, self.line);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub place: Rect,
    /// Without the bar.
    pub work: Rect,
    pub scale: f32,
    pub below: Id,
}
enum Ask {
    /// A drag begins, and the bar looks like this now.
    Look(Option<Look>),
    /// For the window in hand, and on another screen for the one that it changes places with.
    Show([Option<Shown>; 2]),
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
    pub fn show(&self, s: [Option<Shown>; 2]) {
        self.ask(Ask::Show(s));
    }
}
impl Drop for Bubble {
    fn drop(&mut self) {
        self.ask(Ask::End);
    }
}

fn run(asks: &Receiver<Ask>, thread: &AtomicU32) -> Option<()> {
    let _drawing = prepare_thread().ok()?;
    // The second one is made when it is needed first.
    let (mut bar, mut views) = (None, [Some(View::new().ok()?), None]);
    let mut m = MSG::default();
    // SAFETY: the message lives through every call.
    unsafe {
        let _ = PeekMessageW(&mut m, None, WM_APP, WM_APP, PM_NOREMOVE);
        thread.store(GetCurrentThreadId(), SeqCst);
        loop {
            let mut show = None;
            for a in asks.try_iter() {
                match a {
                    Ask::Look(look) => bar = look,
                    // Only the last one counts.
                    Ask::Show(s) => show = Some(s),
                    Ask::End => return Some(()),
                }
            }
            if let Some(s) = show {
                for (v, s) in views.iter_mut().zip(s) {
                    // A picture that fails is one that is missing, and no more.
                    if v.is_none() && s.is_some() {
                        *v = View::new().ok();
                    }
                    let _ = match (v, s) {
                        (Some(v), Some(s)) => v.show(s, bar.as_ref()),
                        (Some(v), None) => v.hide(),
                        (None, _) => Ok(()),
                    };
                }
            }
            loop {
                if GetMessageW(&mut m, None, 0, 0).0 <= 0 {
                    return Some(());
                }
                if let Some(v) = views.iter_mut().flatten().find(|v| m.message == WM_TIMER && m.hwnd == v.window) {
                    let _ = KillTimer(Some(v.window), 1);
                    let _ = v.end();
                } else if m.message == WM_APP && m.hwnd.is_invalid() {
                    break;
                } else {
                    DispatchMessageW(&m);
                }
            }
        }
    }
}

struct View {
    window: HWND,
    gfx: Rc<Gfx>,
    system: System,
    target: DesktopWindowTarget,
    glass: Option<Dressed>,
    shown: Option<Shown>,
}
struct Dressed {
    glass: Glass,
    line: compose::parts::Frame,
    skin: Skin,
}
impl View {
    fn new() -> Result<View> {
        // SAFETY: the window belongs to this thread, and goes with the view.
        unsafe {
            let gfx = Gfx::new()?;
            let system = System::new()?;
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            let name = HSTRING::from(CLASS);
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
            Ok(View { window, gfx, system, target, glass: None, shown: None })
        }
    }
    fn show(&mut self, s: Shown, bar: Option<&Look>) -> Result<()> {
        // Colours are asked for once in a drag. On another screen it is a new one, as nothing glides across the edge between two scales.
        let fresh = self.shown.is_none_or(|w| (w.work, w.scale) != (s.work, s.scale)) || self.glass.is_none();
        if fresh {
            self.dress(&s, bar)?;
        }
        let d = self.glass.as_ref().ok_or_else(Error::empty)?;
        let place = Rect { x: s.place.x - s.work.x, y: s.place.y - s.work.y, ..s.place };
        let r = mantel_kit::shapes::rect(place.x as f32, place.y as f32, place.w as f32, place.h as f32);
        let corner = d.skin.corner * s.scale;
        d.glass.move_to(compose::Shape { rect: r, radius: corner }, d.skin.glide.filter(|_| !fresh))?;
        d.line.go(r, corner, d.skin.glide.filter(|_| !fresh), Duration::ZERO)?;
        if fresh {
            // One pixel less than a whole screen, or Windows could take it for a program that covers one.
            // SAFETY: no pointers.
            unsafe {
                let _ = KillTimer(Some(self.window), 1);
                SetWindowPos(self.window, Some(HWND(s.below as _)), s.work.x, s.work.y, s.work.w, s.work.h - 1, SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER)?;
            }
            d.glass.pop_in((r.cx(), r.cy()), d.skin.time)?;
        }
        self.shown = Some(s);
        Ok(())
    }
    fn dress(&mut self, s: &Shown, bar: Option<&Look>) -> Result<()> {
        let looks = self.system.looks_with(bar);
        let skin = Skin::new(&looks.tokens(), looks.glass);
        let size = (s.work.w as f32, s.work.h as f32);
        let c = &self.gfx.compositor;
        let glass = Glass::new(&self.gfx, size)?;
        // Clear, and without a shadow, which would show through.
        glass.style(&GlassStyle::new(&self.gfx, Backdrop::Wallpaper(c.CreateColorBrush()?.cast()?), s.scale, 0.0)?, &skin.palette)?;
        let line = compose::parts::Frame::new(&self.gfx, size, skin.width * s.scale, skin.line)?;
        glass.above.Children()?.InsertAtTop(&line.visual)?;
        self.target.SetRoot(&glass.root)?;
        self.glass = Some(Dressed { glass, line, skin });
        Ok(())
    }
    fn hide(&mut self) -> Result<()> {
        if self.shown.take().is_none() {
            return Ok(());
        }
        let Some(d) = &self.glass else { return Ok(()) };
        d.glass.pop_out(d.skin.time)?;
        if d.skin.time.is_zero() {
            return self.end();
        }
        // SAFETY: the window is ours.
        unsafe { SetTimer(Some(self.window), 1, d.skin.time.as_millis() as u32, None) };
        Ok(())
    }
    /// It has faded.
    fn end(&mut self) -> Result<()> {
        if self.shown.is_none() {
            // SAFETY: no pointers.
            let _ = unsafe { ShowWindow(self.window, SW_HIDE) };
            self.glass = None;
        }
        Ok(())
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
