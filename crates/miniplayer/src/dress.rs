//! The small window belongs to the browser, and nothing is put into the browser for this: Windows lets one program of the person set
//! place, layer and shape of the window of another. What the browser draws around the page is cut away.
use crate::place::{Rect, Screen};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The same as the ring that the page draws.
const ROUND: f32 = 12.0;

/// How far the page lies inside its window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edges {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}
impl Edges {
    /// Until it can be measured.
    pub fn guess(scale: f32) -> Edges {
        let f = |v: f32| (v * scale).round() as i32;
        Edges { left: f(8.0), top: f(31.0), right: f(8.0), bottom: f(8.0) }
    }
    pub fn around(&self, page: &Rect) -> Rect {
        Rect { x: page.x - self.left, y: page.y - self.top, w: page.w + self.left + self.right, h: page.h + self.top + self.bottom }
    }
}

fn rect(r: RECT) -> Rect {
    Rect { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Small(pub isize);
impl Small {
    fn hwnd(self) -> HWND {
        HWND(self.0 as _)
    }
    pub fn there(self) -> bool {
        // SAFETY: any number may be asked about.
        unsafe { IsWindow(Some(self.hwnd())).as_bool() && IsWindowVisible(self.hwnd()).as_bool() }
    }
    pub fn area(self) -> Rect {
        let mut r = RECT::default();
        // SAFETY: as above. One that is gone leaves it empty.
        let _ = unsafe { GetWindowRect(self.hwnd(), &mut r) };
        rect(r)
    }
    /// Above all others, without a place in the taskbar and in Alt+Tab. True if something had to be done.
    pub fn raise(self) -> bool {
        let want = WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0;
        // SAFETY: no pointers.
        unsafe {
            let now = GetWindowLongPtrW(self.hwnd(), GWL_EXSTYLE) as u32;
            if now & want == want && now & WS_EX_APPWINDOW.0 == 0 {
                return false;
            }
            SetWindowLongPtrW(self.hwnd(), GWL_EXSTYLE, ((now | WS_EX_TOOLWINDOW.0) & !WS_EX_APPWINDOW.0) as isize);
            let _ = SetWindowPos(self.hwnd(), Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        }
        true
    }
    /// So that the page is exactly there, and nothing else of the window can be seen or clicked.
    pub fn place(self, page: &Rect, e: &Edges, scale: f32, new_size: bool) {
        let w = e.around(page);
        let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
        // SAFETY: the region belongs to Windows once it was taken.
        unsafe {
            if new_size {
                let d = (2.0 * ROUND * scale).round() as i32;
                let cut = CreateRoundRectRgn(e.left, e.top, e.left + page.w + 1, e.top + page.h + 1, d, d);
                if SetWindowRgn(self.hwnd(), Some(cut), true) == 0 {
                    let _ = DeleteObject(cut.into());
                }
            }
            // A browser that hangs must not take us with it.
            let _ = SetWindowPos(self.hwnd(), None, w.x, w.y, w.w, w.h, flags | SWP_ASYNCWINDOWPOS | if new_size { Default::default() } else { SWP_NOSIZE });
        }
    }
    /// Minimised or maximised by keys: neither suits it.
    pub fn restore(self) {
        // SAFETY: no pointers.
        unsafe {
            if IsIconic(self.hwnd()).as_bool() || IsZoomed(self.hwnd()).as_bool() {
                let _ = ShowWindowAsync(self.hwnd(), SW_SHOWNOACTIVATE);
            }
        }
    }
    /// Measured at the window in which the browser shows the page. Whatever the browser draws above it, now or later, is outside.
    pub fn edges(self, scale: f32) -> Option<Edges> {
        let (o, found) = (self.area(), child(self.hwnd())?);
        let e = Edges { left: found.x - o.x, top: found.y - o.y, right: o.right() - found.right(), bottom: o.bottom() - found.bottom() };
        let most = (24.0 * scale) as i32;
        ((0..=most).contains(&e.left) && (0..=most).contains(&e.right) && (0..=most).contains(&e.bottom) && (0..=(160.0 * scale) as i32).contains(&e.top)).then_some(e)
    }
    /// An ordinary window again. Only if it stays although nobody looks after it any more.
    pub fn undress(self) {
        // SAFETY: no pointers but none.
        unsafe {
            SetWindowRgn(self.hwnd(), None, true);
            let now = GetWindowLongPtrW(self.hwnd(), GWL_EXSTYLE);
            SetWindowLongPtrW(self.hwnd(), GWL_EXSTYLE, now & !(WS_EX_TOOLWINDOW.0 as isize));
            let _ = SetWindowPos(self.hwnd(), Some(HWND_NOTOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        }
    }
}

fn class(w: HWND) -> String {
    let mut b = [0; 64];
    // SAFETY: the buffer lives through the call.
    let n = unsafe { GetClassNameW(w, &mut b) };
    String::from_utf16_lossy(&b[..n as usize])
}
fn child(w: HWND) -> Option<Rect> {
    let mut found: Option<Rect> = None;
    unsafe extern "system" fn each(w: HWND, to: LPARAM) -> BOOL {
        // SAFETY: `to` is the variable above, for as long as the call lasts.
        unsafe {
            if class(w) == "Chrome_RenderWidgetHostHWND" && IsWindowVisible(w).as_bool() {
                let mut r = RECT::default();
                let _ = GetWindowRect(w, &mut r);
                let (r, found) = (rect(r), &mut *(to.0 as *mut Option<Rect>));
                if found.is_none_or(|f| f.w * f.h < r.w * r.h) {
                    *found = Some(r);
                }
            }
        }
        true.into()
    }
    // SAFETY: as above.
    let _ = unsafe { EnumChildWindows(Some(w), Some(each), LPARAM(&raw mut found as isize)) };
    found.filter(|r| r.w > 0 && r.h > 0)
}

/// The windows of a browser that have a title, shown or not.
pub fn windows_of(process: u32) -> Vec<Small> {
    let mut found = (process, vec![]);
    unsafe extern "system" fn each(w: HWND, to: LPARAM) -> BOOL {
        // SAFETY: `to` is the variable above, for as long as the call lasts.
        unsafe {
            let (process, all) = &mut *(to.0 as *mut (u32, Vec<Small>));
            let mut p = 0;
            GetWindowThreadProcessId(w, Some(&mut p));
            let titled = GetWindowLongPtrW(w, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0;
            if p == *process && titled && GetWindow(w, GW_OWNER).is_err() && class(w).starts_with("Chrome_WidgetWin") {
                all.push(Small(w.0 as isize));
            }
        }
        true.into()
    }
    // SAFETY: as above.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut found as isize)) };
    found.1
}

fn screen(m: HMONITOR) -> Screen {
    let mut i = MONITORINFOEXW::default();
    i.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let (mut x, mut y) = (96, 96);
    // SAFETY: the size says that it is the longer structure.
    unsafe {
        let _ = GetMonitorInfoW(m, (&raw mut i).cast());
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
    }
    let (all, end) = (rect(i.monitorInfo.rcMonitor), i.szDevice.iter().position(|c| *c == 0).unwrap_or(0));
    // A screen that is exchanged for another has the same name.
    Screen { name: format!("{} {}x{}", String::from_utf16_lossy(&i.szDevice[..end]).trim_start_matches(r"\\.\"), all.w, all.h), free: rect(i.monitorInfo.rcWork), scale: x as f32 / 96.0 }
}
pub fn screen_at(p: (i32, i32)) -> Screen {
    // SAFETY: no pointers.
    screen(unsafe { MonitorFromPoint(POINT { x: p.0, y: p.1 }, MONITOR_DEFAULTTONEAREST) })
}
