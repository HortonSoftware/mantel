//! The game whose sound and screen follow each other. Only the process and the window stay with us, never its title or path.
use mantel_capture::geom::{area, Area};
use std::cell::Cell;
use std::time::{Duration, Instant};
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, HWND, RECT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONULL};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Game {
    pub pid: u32,
    pub window: isize,
    pub area: Area,
}

impl Game {
    /// Alt+Tab can minimise a game. Keep its last screen until there is a new one, but never follow a reused window handle.
    fn follow(self, owner: u32, screen: Option<Area>) -> Option<Self> {
        (self.pid == owner).then_some(Self { area: screen.unwrap_or(self.area), ..self })
    }
}

pub(crate) fn detect(previous: Option<Game>) -> Option<Game> {
    let front = unsafe { GetForegroundWindow() };
    let held = previous.and_then(|game| {
        let window = HWND(game.window as _);
        game.follow(pid(window), screen(window))
    });
    if held.is_some_and(|game| game.window == front.0 as isize) {
        return held;
    }
    if let Some(game) = candidate(front, true).or(held) {
        return Some(game);
    }
    // A game can be running on another screen when recording begins. Looking through every visible window on every poll is costly.
    thread_local! {
        static LAST: Cell<Option<Instant>> = const { Cell::new(None) };
    }
    if LAST.get().is_some_and(|t| t.elapsed() < Duration::from_secs(10)) {
        return None;
    }
    LAST.set(Some(Instant::now()));
    mantel_capture::freeze::handles().into_iter().find_map(|(w, _)| candidate(HWND(w as _), false))
}

fn pid(w: HWND) -> u32 {
    let mut id = 0;
    unsafe { GetWindowThreadProcessId(w, Some(&mut id)) };
    id
}

fn screen(w: HWND) -> Option<Area> {
    unsafe {
        if IsIconic(w).as_bool() {
            return None;
        }
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let r = GetMonitorInfoW(MonitorFromWindow(w, MONITOR_DEFAULTTONULL), &mut info).as_bool().then_some(info.rcMonitor)?;
        Some(area(r.left, r.top, r.right - r.left, r.bottom - r.top))
    }
}

fn executable(pid: u32) -> Option<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut path = [0u16; 1024];
        let mut n = path.len() as u32;
        let result = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut n);
        let _ = CloseHandle(handle);
        result.ok()?;
        Some(String::from_utf16_lossy(&path[..n as usize]))
    }
}

fn candidate(w: HWND, front: bool) -> Option<Game> {
    let pid = pid(w);
    if pid == 0 || pid == std::process::id() {
        return None;
    }
    unsafe {
        let flags = GetWindowLongPtrW(w, GWL_EXSTYLE) as u32;
        if flags & (WS_EX_TOOLWINDOW.0 | WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0) != 0 || !IsWindowVisible(w).as_bool() {
            return None;
        }
        let area = screen(w)?;
        let mut name = [0u16; 128];
        let n = GetClassNameW(w, &mut name).max(0) as usize;
        let class = String::from_utf16_lossy(&name[..n]);
        let path = executable(pid).unwrap_or_default();
        let full = || {
            let mut r = RECT::default();
            if !front || GetWindowRect(w, &mut r).is_err() || (r.left, r.top, r.right, r.bottom) != (area.x, area.y, area.right(), area.bottom()) {
                return false;
            }
            let style = WINDOW_STYLE(GetWindowLongPtrW(w, GWL_STYLE) as u32);
            (!IsZoomed(w).as_bool() && style.contains(WS_POPUP) && !style.contains(WS_CAPTION)) || SHQueryUserNotificationState().is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN)
        };
        game(&path, &class, full).then_some(Game { pid, window: w.0 as isize, area })
    }
}

/// Engine windows and game installs can be recognised even in a window. Only the foreground gets the less certain full-screen test.
fn game(path: &str, class: &str, full: impl FnOnce() -> bool) -> bool {
    let path = path.to_ascii_lowercase();
    let file = path.rsplit('\\').next().unwrap_or_default();
    if class.starts_with("Chrome_WidgetWin")
        || matches!(class, "MozillaWindowClass" | "Progman" | "WorkerW" | "ApplicationFrameWindow" | "Windows.UI.Core.CoreWindow" | "#32770")
        || path.get(2..).is_some_and(|p| p.starts_with(r"\windows\"))
        || file.starts_with("mantel-")
        || file.ends_with("launcher.exe")
        || matches!(
            file,
            "chrome.exe"
                | "msedge.exe"
                | "firefox.exe"
                | "discord.exe"
                | "spotify.exe"
                | "powerpnt.exe"
                | "vlc.exe"
                | "mpv.exe"
                | "mpc-hc64.exe"
                | "mpc-be64.exe"
                | "potplayermini64.exe"
                | "wmplayer.exe"
                | "obs64.exe"
                | "losslessscaling.exe"
                | "wallpaper32.exe"
                | "wallpaper64.exe"
                | "blender.exe"
                | "unrealeditor.exe"
        )
    {
        return false;
    }
    matches!(class, "UnityWndClass" | "UnrealWindow" | "Valve001" | "Godot" | "LWJGL")
        || matches!(file, "robloxplayerbeta.exe" | "league of legends.exe")
        || file.ends_with("-win64-shipping.exe")
        || [r"\steamapps\common\", r"\xboxgames\", r"\epic games\", r"\gog games\"].into_iter().any(|dir| path.contains(dir))
        || full()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windowed_games_and_full_screen_apps() {
        assert!(game("", "UnityWndClass", || false), "protected game");
        assert!(game(r"D:\SteamApps\Common\Example\play.exe", "Window", || false));
        assert!(game(r"D:\Example\Windows\Binaries\Example-Win64-Shipping.exe", "Window", || false));
        assert!(!game(r"D:\SteamApps\Common\Example\Launcher.exe", "Window", || true));
        assert!(!game(r"D:\Apps\player.exe", "Chrome_WidgetWin_1", || true));
        assert!(!game(r"D:\Apps\vlc.exe", "Window", || true));
        assert!(!game(r"C:\Windows\explorer.exe", "WorkerW", || true));
        assert!(!game("app.exe", "Window", || false));
        assert!(game("app.exe", "Window", || true));
    }

    #[test]
    fn game_follows_moves_and_survives_alt_tab_until_exit() {
        let start = Game { pid: 7, window: 4, area: area(0, 0, 1920, 1080) };
        let other = area(-2560, -180, 2560, 1440);
        let moved = start.follow(7, Some(other)).unwrap();
        assert_eq!(moved.area, other);
        assert_eq!(moved.follow(7, None), Some(moved));
        assert_eq!(moved.follow(0, None), None);
        assert_eq!(moved.follow(8, Some(other)), None);
    }
}
