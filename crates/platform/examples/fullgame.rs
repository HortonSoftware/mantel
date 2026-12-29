//! Alt+Tab with a game that owns the screen, tried by hand on a PC that nobody is using: it takes the screen and presses keys.
//! `fullgame play [top] [clip]`: the game, Direct3D 11 in exclusive full screen, at 1920x1080 or with `native` as large as the desktop.
//! `fullgame try <file> [holds=60,700]`: starts it, switches out and back again, holding Alt that long, and writes down what was in front; with
//! `twice` two quick presses in a row, which end where they began. `fullgame front`: only says what is in front.
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const GAME: PCWSTR = w!("MantelTestGame");
const NOTE: PCWSTR = w!("MantelTestNote");
static ACTIVE: AtomicBool = AtomicBool::new(true);
static WAS: AtomicIsize = AtomicIsize::new(0);

unsafe extern "system" fn on(w: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_ACTIVATEAPP => ACTIVE.store(wp.0 != 0, Relaxed),
            WM_CLOSE | WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(w, m, wp, lp),
        }
        LRESULT(0)
    }
}
fn window(class: PCWSTR, title: PCWSTR, ex: WINDOW_EX_STYLE, style: WINDOW_STYLE, (x, y, w, h): (i32, i32, i32, i32)) -> HWND {
    unsafe {
        let me = GetModuleHandleW(None).unwrap();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(on),
            hInstance: me.into(),
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap(),
            hbrBackground: HBRUSH(6 as _),
            ..Default::default()
        });
        CreateWindowExW(ex, class, title, style, x, y, w, h, None, None, Some(me.into()), None).unwrap()
    }
}
fn pump() -> bool {
    let mut m = MSG::default();
    unsafe {
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
            if m.message == WM_QUIT {
                return false;
            }
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    true
}

/// Ends by itself after two minutes, whatever happens to the one who started it.
fn play(top: bool, clip: bool, native: bool) -> Result<()> {
    unsafe {
        let (wide, high) = if native { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) } else { (1920, 1080) };
        let ex = if top { WS_EX_TOPMOST } else { Default::default() };
        let w = window(GAME, w!("Mantel test game"), ex, WS_POPUP | WS_VISIBLE, (0, 0, wide, high));
        let d = DXGI_SWAP_CHAIN_DESC {
            BufferDesc: DXGI_MODE_DESC {
                Width: wide as u32,
                Height: high as u32,
                RefreshRate: DXGI_RATIONAL { Numerator: 60, Denominator: 1 },
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                ..Default::default()
            },
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 1,
            OutputWindow: w,
            Windowed: true.into(),
            SwapEffect: DXGI_SWAP_EFFECT_DISCARD,
            Flags: DXGI_SWAP_CHAIN_FLAG_ALLOW_MODE_SWITCH.0 as u32,
        };
        let (mut chain, mut device, mut cx) = (None, None, None);
        D3D11CreateDeviceAndSwapChain(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_FLAG(0),
            None,
            D3D11_SDK_VERSION,
            Some(&d),
            Some(&mut chain),
            Some(&mut device),
            None,
            Some(&mut cx),
        )?;
        let (chain, device, cx): (IDXGISwapChain, ID3D11Device, ID3D11DeviceContext) = (chain.unwrap(), device.unwrap(), cx.unwrap());
        let _ = SetForegroundWindow(w);
        let from = Instant::now();
        let mut n = 0u32;
        while pump() && from.elapsed() < Duration::from_secs(120) {
            let mut full = FALSE;
            let _ = chain.GetFullscreenState(Some(&mut full), None);
            WAS.store(full.as_bool() as isize, Relaxed);
            let _ = SetPropW(w, w!("full"), Some(HANDLE(if full.as_bool() { 2 } else { 1 } as _)));
            if ACTIVE.load(Relaxed) && !IsIconic(w).as_bool() {
                if !full.as_bool() {
                    // As games do: whenever it is in front, it takes the screen again.
                    let _ = chain.SetFullscreenState(true, None);
                    let _ = chain.ResizeBuffers(0, 0, 0, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG_ALLOW_MODE_SWITCH);
                }
                if clip {
                    let mut r = RECT::default();
                    let _ = GetWindowRect(w, &mut r);
                    let _ = ClipCursor(Some(&r));
                }
                if let Ok(back) = chain.GetBuffer::<ID3D11Texture2D>(0) {
                    let mut view = None;
                    device.CreateRenderTargetView(&back, None, Some(&mut view))?;
                    n = n.wrapping_add(1);
                    let v = (n % 240) as f32 / 480.0;
                    cx.ClearRenderTargetView(view.as_ref().unwrap(), &[0.05, v, 0.3, 1.0]);
                }
                let _ = chain.Present(1, DXGI_PRESENT(0));
            } else {
                if clip && !ACTIVE.load(Relaxed) {
                    let _ = ClipCursor(None);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        let _ = chain.SetFullscreenState(false, None);
        let _ = DestroyWindow(w);
    }
    Ok(())
}

fn key(v: VIRTUAL_KEY, up: bool) {
    let scan = unsafe { MapVirtualKeyW(v.0 as u32, MAPVK_VK_TO_VSC) } as u16;
    let i = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: v, wScan: scan, dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() }, ..Default::default() } } };
    if unsafe { SendInput(&[i], size_of::<INPUT>() as i32) } != 1 {
        eprintln!("a key was refused");
    }
}
fn name(w: HWND) -> String {
    let mut b = [0u16; 128];
    let n = unsafe { GetClassNameW(w, &mut b) } as usize;
    if n == 0 {
        "nothing".into()
    } else {
        String::from_utf16_lossy(&b[..n])
    }
}
/// What there is to see, in one line. Classes only: titles are nobody's business.
fn state(game: HWND) -> String {
    unsafe {
        let full = GetPropW(game, w!("full")).0 as isize == 2;
        let mut m = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
        let _ = EnumDisplaySettingsW(None, ENUM_CURRENT_SETTINGS, &mut m);
        let alt = GetAsyncKeyState(VK_MENU.0 as i32) < 0;
        let told = windows::Win32::UI::Shell::SHQueryUserNotificationState().map_or(0, |s| s.0);
        format!("told={told} front={} minimised={} owns-screen={} mode={}x{} alt={}", name(GetForegroundWindow()), IsIconic(game).as_bool(), full, m.dmPelsWidth, m.dmPelsHeight, alt)
    }
}
struct Log(String, Instant, String);
impl Log {
    fn say(&mut self, s: &str) {
        let _ = writeln!(self.0, "{:>7} {s}", self.1.elapsed().as_millis());
    }
    fn watch(&mut self, game: HWND, ms: u64) {
        let until = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < until {
            pump();
            let s = state(game);
            if s != self.2 {
                self.say(&s);
                self.2 = s;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
fn front(w: HWND) {
    // This one was not started by a click, so Windows has to be asked the long way.
    unsafe {
        let there = GetWindowThreadProcessId(GetForegroundWindow(), None);
        let me = GetCurrentThreadId();
        let _ = AttachThreadInput(me, there, true);
        let _ = SetForegroundWindow(w);
        let _ = AttachThreadInput(me, there, false);
    }
}

fn attempt(file: &str, args: &[String]) {
    let mut log = Log(String::new(), Instant::now(), String::new());
    let note = window(NOTE, w!("Mantel test note"), Default::default(), WS_OVERLAPPEDWINDOW | WS_VISIBLE, (200, 200, 900, 600));
    front(note);
    log.watch(note, 700);
    let mut child = std::process::Command::new(std::env::current_exe().unwrap()).arg("play").args(args).spawn().unwrap();
    let mut game = HWND::default();
    for _ in 0..100 {
        pump();
        if let Ok(w) = unsafe { FindWindowW(GAME, None) } {
            game = w;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    front(game);
    log.watch(game, 4000);
    let (mut good, mut all) = (0, 0);
    let ready = name(unsafe { GetForegroundWindow() }) == "MantelTestGame";
    log.say(if ready { "ready: the game is in front" } else { "NOT READY: the game never came to the front" });
    // Quick, slow, quick, slow: each time out and back.
    let holds: Vec<u64> = args.iter().find_map(|a| a.strip_prefix("holds=")).unwrap_or("60,700,60,700").split(',').filter_map(|n| n.parse().ok()).collect();
    let twice = args.iter().any(|a| a == "twice");
    for (round, hold) in holds.into_iter().enumerate() {
        for out in [true, false] {
            if !ready {
                break;
            }
            log.say(&format!("--- round {} {} {}", round + 1, if hold < 90 { "quick" } else { "slow" }, if out { "out" } else { "back" }));
            if twice {
                for _ in 0..2 {
                    for (k, up) in [(VK_MENU, false), (VK_TAB, false), (VK_TAB, true), (VK_MENU, true)] {
                        key(k, up);
                        log.watch(game, 25);
                    }
                    log.watch(game, 90);
                }
                log.watch(game, 2500);
            }
            key(VK_MENU, false);
            log.watch(game, 40);
            key(VK_TAB, false);
            log.watch(game, 30);
            key(VK_TAB, true);
            log.watch(game, hold);
            key(VK_MENU, true);
            log.watch(game, 3500);
            let (f, small) = unsafe { (GetForegroundWindow(), IsIconic(game).as_bool()) };
            let full = unsafe { GetPropW(game, w!("full")).0 as isize == 2 };
            let ok = if out { f == note && !full } else { f == game && !small && full };
            all += 1;
            good += ok as i32;
            log.say(if ok { "OK" } else { "WRONG" });
            if !ok {
                // So that the next one starts from the right place.
                front(if out { note } else { game });
                if !out {
                    unsafe {
                        let _ = ShowWindow(game, SW_RESTORE);
                    }
                }
                log.watch(game, 2500);
            }
        }
    }
    for k in [VK_TAB, VK_MENU] {
        key(k, true);
    }
    log.say(&format!("RESULT {good} of {all}"));
    unsafe {
        let _ = PostMessageW(Some(game), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
    log.watch(game, 1500);
    let _ = child.kill();
    let _ = std::fs::write(file, log.0);
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let a: Vec<String> = std::env::args().skip(1).collect();
    let has = |s: &str| a.iter().any(|x| x == s);
    match a.first().map(String::as_str) {
        Some("play") => play(has("top"), has("clip"), has("native")).unwrap(),
        Some("try") => attempt(&a[1], &a[2..]),
        Some("front") => std::fs::write(&a[1], state(HWND::default())).unwrap(),
        _ => eprintln!("play [top] [clip] | try <file> [top] [clip] | front <file>"),
    }
}
