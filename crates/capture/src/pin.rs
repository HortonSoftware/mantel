//! A picture that stays on top of everything until it is closed. It is moved by pulling it anywhere, the wheel makes it larger and
//! smaller, and Esc, a double click or its button closes it.
use crate::geom::{area, Area};
use crate::shots::Picture;
use mantel_kit::compose::glass::fade;
use mantel_kit::compose::{Gfx, Layer};
use mantel_kit::corners;
use mantel_kit::shapes::color::Color;
use mantel_kit::shapes::rect;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows_numerics::{Vector2, Vector3};

struct Pin {
    window: HWND,
    _target: DesktopWindowTarget,
    picture: Layer,
    button: Layer,
    full: (i32, i32),
    zoom: f32,
    scale: f32,
}
thread_local! {
    static PINS: RefCell<Vec<Pin>> = const { RefCell::new(vec![]) };
    static GONE: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

pub fn any() -> bool {
    PINS.with_borrow(|p| !p.is_empty())
}
/// Called after each pin that closes.
pub fn on_gone(f: Rc<dyn Fn()>) {
    GONE.replace(Some(f));
}
/// How round they all are, when that has changed.
pub fn round(corners: u8) {
    PINS.with_borrow(|p| p.iter().for_each(|p| corners::give(p.window, corners)));
}
pub fn close_all() {
    let all: Vec<HWND> = PINS.with_borrow(|p| p.iter().map(|p| p.window).collect());
    all.into_iter().for_each(close);
}

/// The size at a zoom, around the same middle.
fn zoomed(now: Area, full: (i32, i32), zoom: f32) -> Area {
    let (w, h) = (((full.0 as f32 * zoom).round() as i32).max(1), ((full.1 as f32 * zoom).round() as i32).max(1));
    area(now.x + (now.w - w) / 2, now.y + (now.h - h) / 2, w, h)
}
fn next_zoom(zoom: f32, notches: f32) -> f32 {
    let z = (zoom * 1.1f32.powf(notches)).clamp(0.2, 4.0);
    // On the way past its real size it stops there, where it is sharp.
    if (zoom < 0.99 && z > 1.0) || (zoom > 1.01 && z < 1.0) || (z - 1.0).abs() < 0.03 {
        1.0
    } else {
        z
    }
}
fn button(size: (i32, i32), scale: f32) -> Area {
    let (d, gap) = ((26.0 * scale) as i32, (6.0 * scale) as i32);
    area(size.0 - d - gap, gap, d, d)
}

pub fn show(gfx: &Rc<Gfx>, p: &Picture, at: Area, scale: f32, corners: u8) -> Result<()> {
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: w!("Mantel.Pin"),
            ..Default::default()
        };
        RegisterClassExW(&class);
        let c = &gfx.compositor;
        let root = c.CreateContainerVisual()?;
        let (picture, cross) = (gfx.layer()?, gfx.layer()?);
        picture.paint(p.w as f32, p.h as f32, 1.0, |q| q.pixels(p.w, p.h, &p.bgra, (0, 0)))?;
        picture.stretch()?;
        let b = button((at.w, at.h), scale);
        cross.paint(b.w as f32, b.h as f32, 1.0, |q| {
            let r = q.area();
            q.circle(r.cx(), r.cy(), r.w / 2.0, Color::BLACK.alpha(0.62));
            q.icon(mantel_protocol::glyph::find("close").unwrap_or('x'), rect(0.0, 0.0, r.w, r.h), 11.0 * scale, Color::WHITE);
        })?;
        cross.visual.SetOpacity(0.0)?;
        root.Children()?.InsertAtTop(&picture.visual)?;
        root.Children()?.InsertAtTop(&cross.visual)?;
        // The thick frame is never seen; with it Windows adds the shadow and round corners.
        let w = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class.lpszClassName,
            w!("Picture"),
            WS_POPUP | WS_THICKFRAME,
            at.x,
            at.y,
            at.w,
            at.h,
            None,
            None,
            Some(instance),
            None,
        )?;
        let made: Result<DesktopWindowTarget> = (|| {
            corners::give(w, corners);
            let _ = DwmExtendFrameIntoClientArea(w, &MARGINS { cyTopHeight: 1, ..Default::default() });
            let target = c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(w, false)?;
            target.SetRoot(&root)?;
            Ok(target)
        })();
        let target = made.inspect_err(|_| {
            let _ = DestroyWindow(w);
        })?;
        PINS.with_borrow_mut(|v| v.push(Pin { window: w, _target: target, picture, button: cross, full: (at.w, at.h), zoom: 1.0, scale }));
        lay(w, at.w, at.h);
        SetWindowPos(w, Some(HWND_TOPMOST), at.x, at.y, at.w, at.h, SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_SHOWWINDOW)
    }
}
fn with<T>(w: HWND, f: impl FnOnce(&mut Pin) -> T) -> Option<T> {
    PINS.with(|p| p.try_borrow_mut().ok()?.iter_mut().find(|p| p.window == w).map(f))
}
fn lay(w: HWND, dx: i32, dy: i32) {
    with(w, |p| {
        let b = button((dx, dy), p.scale);
        let _ = p.picture.visual.SetSize(Vector2 { X: dx as f32, Y: dy as f32 });
        let _ = p.button.visual.SetOffset(Vector3 { X: b.x as f32, Y: b.y as f32, Z: 0.0 });
    });
}
fn hover(w: HWND, on: bool) {
    with(w, |p| fade(&p.button.visual, None, on as u8 as f32, Duration::from_millis(120), Duration::ZERO));
}
fn close(w: HWND) {
    let gone = PINS.with_borrow_mut(|v| v.iter().position(|p| p.window == w).map(|i| v.remove(i)));
    if gone.is_some() {
        drop(gone);
        unsafe {
            let _ = DestroyWindow(w);
        }
        if let Some(f) = GONE.with_borrow(|g| g.clone()) {
            f();
        }
    }
}

unsafe extern "system" fn procedure(w: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let size = || {
            let mut r = RECT::default();
            let _ = GetClientRect(w, &mut r);
            (r.right, r.bottom)
        };
        match m {
            WM_NCCALCSIZE if wp.0 != 0 => return LRESULT(0),
            WM_NCACTIVATE => return DefWindowProcW(w, m, wp, LPARAM(-1)),
            WM_ERASEBKGND => return LRESULT(1),
            WM_NCHITTEST => {
                let mut p = POINT { x: lp.0 as i16 as i32, y: (lp.0 >> 16) as i16 as i32 };
                let _ = ScreenToClient(w, &mut p);
                let on = with(w, |q| button(size(), q.scale).contains(p.x, p.y)) == Some(true);
                return LRESULT(if on { HTCLIENT } else { HTCAPTION } as isize);
            }
            WM_NCMOUSEMOVE | WM_MOUSEMOVE => {
                hover(w, true);
                let flags = if m == WM_MOUSEMOVE { TME_LEAVE } else { TME_LEAVE | TME_NONCLIENT };
                let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: flags, hwndTrack: w, dwHoverTime: 0 });
            }
            WM_NCMOUSELEAVE | WM_MOUSELEAVE => hover(w, false),
            WM_LBUTTONUP | WM_NCLBUTTONDBLCLK | WM_CLOSE => {
                close(w);
                return LRESULT(0);
            }
            WM_KEYDOWN if wp.0 as u16 == VK_ESCAPE.0 => {
                close(w);
                return LRESULT(0);
            }
            WM_MOUSEWHEEL => {
                let notches = (wp.0 >> 16) as i16 as f32 / 120.0;
                let mut r = RECT::default();
                let _ = GetWindowRect(w, &mut r);
                let to = with(w, |p| {
                    p.zoom = next_zoom(p.zoom, notches);
                    zoomed(area(r.left, r.top, r.right - r.left, r.bottom - r.top), p.full, p.zoom)
                });
                if let Some(a) = to {
                    let _ = SetWindowPos(w, None, a.x, a.y, a.w, a.h, SWP_NOZORDER | SWP_NOACTIVATE);
                }
                return LRESULT(0);
            }
            WM_SIZE => {
                let (dx, dy) = size();
                lay(w, dx, dy);
            }
            _ => {}
        }
        DefWindowProcW(w, m, wp, lp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_pin_grows_around_its_middle_and_rests_at_its_real_size() {
        assert_eq!(zoomed(area(100, 100, 200, 100), (200, 100), 2.0), area(0, 50, 400, 200));
        assert_eq!(next_zoom(0.95, 1.0), 1.0);
        assert_eq!(next_zoom(1.05, -1.0), 1.0);
        assert!(next_zoom(1.0, 1.0) > 1.05 && next_zoom(1.0, -1.0) < 0.95, "it leaves it again");
        assert_eq!(next_zoom(4.0, 9.0), 4.0);
        assert!(mantel_protocol::glyph::find("close").is_some());
    }
}
