//! Takes the pictures of the screens, with Windows Graphics Capture: it is quick, works on every kind of screen and graphics card, and
//! leaves the pointer out. The graphics device it needs is made for each capture and goes with it, because its driver costs far
//! more memory than all the rest, and nearly always nothing is being captured.
use crate::geom::{area, Area, Screen};
use crate::shots::{Shot, Shots};
use std::sync::mpsc::channel;
use std::sync::OnceLock;
use std::time::Duration;
use windows::core::*;
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::*;
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020, DXGI_FORMAT_R16G16B16A16_FLOAT};
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug)]
pub struct Monitor {
    handle: isize,
    pub screen: Screen,
    /// Set if it shows HDR: how bright ordinary white is on it, as a multiple of 80 nits.
    pub white: Option<f32>,
}

/// The screens as they are now. The program has to be aware of the scale of each.
pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn one(h: HMONITOR, _: HDC, _: *mut RECT, to: LPARAM) -> BOOL {
        unsafe {
            (*(to.0 as *mut Vec<HMONITOR>)).push(h);
        }
        true.into()
    }
    let mut all: Vec<HMONITOR> = vec![];
    let bright = bright();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(one), LPARAM(&mut all as *mut _ as isize));
        let mut out: Vec<Monitor> = all
            .into_iter()
            .filter_map(|h| {
                let mut i = MONITORINFOEXW { monitorInfo: MONITORINFO { cbSize: size_of::<MONITORINFOEXW>() as u32, ..Default::default() }, ..Default::default() };
                GetMonitorInfoW(h, &mut i as *mut _ as _).as_bool().then_some(())?;
                let r = i.monitorInfo.rcMonitor;
                let (mut dx, mut dy) = (96, 96);
                let _ = GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
                let white = bright.contains(&(h.0 as isize)).then(|| white(&i.szDevice).unwrap_or(2.5));
                Some(Monitor { handle: h.0 as isize, screen: Screen { area: area(r.left, r.top, r.right - r.left, r.bottom - r.top), scale: dx as f32 / 96.0 }, white })
            })
            .collect();
        // The main one first.
        out.sort_by_key(|m| (m.screen.area.x, m.screen.area.y) != (0, 0));
        out
    }
}
/// The screens that show HDR now.
fn bright() -> Vec<isize> {
    let mut out = vec![];
    unsafe {
        let Ok(f) = CreateDXGIFactory1::<IDXGIFactory1>() else { return out };
        for a in (0..).map_while(|i| f.EnumAdapters1(i).ok()) {
            for o in (0..).map_while(|i| a.EnumOutputs(i).ok()) {
                if let Ok(d) = o.cast::<IDXGIOutput6>().and_then(|o| o.GetDesc1()) {
                    if d.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020 {
                        out.push(d.Monitor.0 as isize);
                    }
                }
            }
        }
    }
    out
}
/// How bright the person has set ordinary content to be on an HDR screen.
fn white(device: &[u16; 32]) -> Option<f32> {
    unsafe {
        let (mut np, mut nm) = (0, 0);
        GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm).ok().ok()?;
        let (mut p, mut m) = (vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize], vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize]);
        QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, p.as_mut_ptr(), &mut nm, m.as_mut_ptr(), None).ok().ok()?;
        for path in &p[..np as usize] {
            let mut name = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            name.header =
                DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, size: size_of_val(&name) as u32, adapterId: path.sourceInfo.adapterId, id: path.sourceInfo.id };
            if DisplayConfigGetDeviceInfo(&mut name.header) != 0 || name.viewGdiDeviceName != *device {
                continue;
            }
            let mut level = DISPLAYCONFIG_SDR_WHITE_LEVEL::default();
            level.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL,
                size: size_of_val(&level) as u32,
                adapterId: path.targetInfo.adapterId,
                id: path.targetInfo.id,
            };
            if DisplayConfigGetDeviceInfo(&mut level.header) == 0 && level.SDRWhiteLevel > 0 {
                return Some(level.SDRWhiteLevel as f32 / 1000.0);
            }
        }
        None
    }
}

impl Monitor {
    /// What Windows Graphics Capture takes its pictures of.
    pub fn item(&self) -> Result<GraphicsCaptureItem> {
        unsafe { factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?.CreateForMonitor(HMONITOR(self.handle as _)) }
    }
}
/// The same for a window.
pub fn window_item(handle: isize) -> Result<GraphicsCaptureItem> {
    unsafe { factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?.CreateForWindow(HWND(handle as _)) }
}

/// The windows that can be seen, the front one first, each as large as it looks. No names are read.
pub fn windows() -> Vec<Area> {
    handles().into_iter().map(|w| w.1).collect()
}
/// The same with the handle of each, for recording one of them.
pub fn handles() -> Vec<(isize, Area)> {
    unsafe extern "system" fn one(w: HWND, to: LPARAM) -> BOOL {
        unsafe {
            (*(to.0 as *mut Vec<(isize, Area)>)).extend(seen(w).map(|a| (w.0 as isize, a)));
        }
        true.into()
    }
    let mut out: Vec<(isize, Area)> = vec![];
    unsafe {
        let _ = EnumWindows(Some(one), LPARAM(&mut out as *mut _ as isize));
    }
    out
}
fn seen(w: HWND) -> Option<Area> {
    unsafe {
        let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(w, GWL_EXSTYLE) as u32);
        // Such windows let clicks through or lie over whole screens, as those of a bar do. Nobody means them.
        if !IsWindowVisible(w).as_bool() || IsIconic(w).as_bool() || ex.contains(WS_EX_TRANSPARENT) || (ex.contains(WS_EX_TOOLWINDOW) && !ex.contains(WS_EX_APPWINDOW)) {
            return None;
        }
        let mut process = 0;
        GetWindowThreadProcessId(w, Some(&mut process));
        // On another desktop, or an app that Windows has put to sleep.
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(w, DWMWA_CLOAKED, &mut cloaked as *mut _ as _, 4);
        let mut class = [0u16; 64];
        let n = GetClassNameW(w, &mut class).max(0) as usize;
        // The wallpaper is a window, too.
        let wall = ["Progman", "WorkerW"].contains(&String::from_utf16_lossy(&class[..n]).as_str());
        if cloaked != 0 || wall || process == GetCurrentProcessId() {
            return None;
        }
        let mut r = RECT::default();
        // Without the broad invisible border that windows are resized by.
        DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as _, size_of::<RECT>() as u32).or_else(|_| GetWindowRect(w, &mut r)).ok()?;
        let a = area(r.left, r.top, r.right - r.left, r.bottom - r.top);
        (a.w >= 24 && a.h >= 24).then_some(a)
    }
}

/// Freezes all screens. Takes the calling thread for as long as it lasts, so it is best one without windows.
pub fn freeze(monitors: &[Monitor]) -> Result<Shots> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let grab = Grab::new(D3D_DRIVER_TYPE_HARDWARE)?;
        // All begin before the first is waited for, so that they show the same moment.
        let begun: Vec<_> = monitors.iter().map(|m| grab.begin(&m.item()?, m.white)).collect();
        let shots = monitors.iter().zip(begun).map(|(m, b)| {
            let a = m.screen.area;
            let (w, h, bgra) = grab.finish(b?)?;
            // It was turned or changed just now.
            if (w, h) != (a.w as u32, a.h as u32) {
                return Err(Error::new(E_CHANGED_STATE, "a screen has changed its size"));
            }
            Ok(Shot { screen: m.screen, bgra })
        });
        shots.collect::<Result<Vec<_>>>().map(Shots::new)
    }
}

/// A device and what turns a frame on it into pixels.
pub struct Grab {
    device: ID3D11Device,
    direct: IDirect3DDevice,
}
pub struct Begun {
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    came: std::sync::mpsc::Receiver<()>,
    white: Option<f32>,
}
impl Begun {
    /// Whether a frame is there. The first one tells only once.
    pub fn came(&self) -> bool {
        self.came.try_recv().is_ok()
    }
}
impl Drop for Begun {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

impl Grab {
    pub fn new(kind: D3D_DRIVER_TYPE) -> Result<Grab> {
        unsafe {
            let mut d = None;
            D3D11CreateDevice(None, kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut d), None, None)?;
            let device = d.ok_or_else(Error::empty)?;
            let direct = CreateDirect3D11DeviceFromDXGIDevice(&device.cast::<IDXGIDevice>()?)?.cast()?;
            Ok(Grab { device, direct })
        }
    }
    /// `white` asks for all the light there is, to be mapped later.
    pub fn begin(&self, item: &GraphicsCaptureItem, white: Option<f32>) -> Result<Begun> {
        let format = if white.is_some() { DirectXPixelFormat::R16G16B16A16Float } else { DirectXPixelFormat::B8G8R8A8UIntNormalized };
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&self.direct, format, 1, item.Size()?)?;
        let session = pool.CreateCaptureSession(item)?;
        // Older versions of Windows know neither: the pointer is in the picture then, and a yellow line flashes up around the screen.
        let _ = session.SetIsCursorCaptureEnabled(false);
        let _ = session.SetIsBorderRequired(false);
        let (tell, came) = channel();
        pool.FrameArrived(&TypedEventHandler::new(move |_, _| {
            let _ = tell.send(());
            Ok(())
        }))?;
        let b = Begun { pool, session, came, white };
        b.session.StartCapture()?;
        Ok(b)
    }
    pub fn finish(&self, b: Begun) -> Result<(u32, u32, Vec<u8>)> {
        // The first frame comes with the next picture of the screen. If none comes, something is wrong.
        b.came.recv_timeout(Duration::from_secs(2)).map_err(|_| Error::new(E_FAIL, "Windows gave no picture of the screen"))?;
        let frame = b.pool.TryGetNextFrame()?;
        unsafe {
            let texture: ID3D11Texture2D = frame.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()?;
            let mut d = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut d);
            let size = frame.ContentSize()?;
            let (w, h) = (d.Width.min(size.Width as u32), d.Height.min(size.Height as u32));
            (d.Usage, d.BindFlags, d.CPUAccessFlags, d.MiscFlags) = (D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32, 0);
            let mut read = None;
            self.device.CreateTexture2D(&d, None, Some(&mut read))?;
            let read = read.ok_or_else(Error::empty)?;
            let context = self.device.GetImmediateContext()?;
            context.CopyResource(&read, &texture);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            context.Map(&read, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let float = d.Format == DXGI_FORMAT_R16G16B16A16_FLOAT;
            let row = w as usize * if float { 8 } else { 4 };
            let data = std::slice::from_raw_parts(m.pData as *const u8, m.RowPitch as usize * (h as usize - 1) + row);
            let out = if float { tone::map(data, m.RowPitch as usize, w as usize, h as usize, b.white.unwrap_or(1.0)) } else { opaque(data, m.RowPitch as usize, row) };
            context.Unmap(&read, 0);
            Ok((w, h, out))
        }
    }
}
fn opaque(data: &[u8], pitch: usize, row: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len().div_ceil(pitch) * row);
    data.chunks(pitch).for_each(|l| out.extend_from_slice(&l[..row]));
    out.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    out
}

/// From the light of an HDR screen to ordinary pixels.
pub mod tone {
    use super::OnceLock;

    /// A number with 16 bits, as graphics cards write it.
    fn half(v: u16) -> f32 {
        let (e, m) = ((v >> 10) & 31, (v & 1023) as f32);
        let n = match e {
            0 => m / 1024.0 * 2f32.powi(-14),
            // Endless, or not a number.
            31 => 0.0,
            _ => (1.0 + m / 1024.0) * 2f32.powi(e as i32 - 15),
        };
        if v & 0x8000 != 0 {
            -n
        } else {
            n
        }
    }
    fn curve(v: f32) -> f32 {
        if v <= 0.0031308 {
            v * 12.92
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        }
    }
    /// Light, where 1 is ordinary white. Up to there nothing changes, so a window looks in the picture as it does on any other screen.
    /// What is brighter keeps its hue and turns towards white the brighter it is.
    pub fn one(c: [f32; 3]) -> [f32; 3] {
        let c = c.map(|v| v.max(0.0));
        let most = c[0].max(c[1]).max(c[2]);
        if most <= 1.0 {
            return c;
        }
        let pale = 1.0 - 1.0 / (1.0 + 0.35 * (most - 1.0));
        c.map(|v| v / most * (1.0 - pale) + pale)
    }
    /// `white`: how many times 80 nits, which are 1 in the frame, ordinary white has.
    pub fn map(data: &[u8], pitch: usize, w: usize, h: usize, white: f32) -> Vec<u8> {
        static HALVES: OnceLock<Vec<f32>> = OnceLock::new();
        static CURVE: OnceLock<Vec<u8>> = OnceLock::new();
        let halves = HALVES.get_or_init(|| (0..=u16::MAX).map(half).collect());
        // Fine enough that each of the 256 steps is met, also the narrow ones in the dark.
        let steps = CURVE.get_or_init(|| (0..=16384).map(|i| (curve(i as f32 / 16384.0) * 255.0).round() as u8).collect());
        let mut out = vec![0u8; w * h * 4];
        let part = h.div_ceil(std::thread::available_parallelism().map_or(4, |n| n.get()).min(8)).max(1);
        std::thread::scope(|s| {
            for (i, rows) in out.chunks_mut(part * w * 4).enumerate() {
                s.spawn(move || {
                    for (y, row) in rows.chunks_exact_mut(w * 4).enumerate() {
                        let from = &data[(i * part + y) * pitch..][..w * 8];
                        for (o, p) in row.chunks_exact_mut(4).zip(from.chunks_exact(8)) {
                            let c = one([0, 2, 4].map(|n| halves[u16::from_le_bytes([p[n], p[n + 1]]) as usize] / white));
                            let [r, g, b] = c.map(|v| steps[(v * 16384.0 + 0.5) as usize]);
                            o.copy_from_slice(&[b, g, r, 255]);
                        }
                    }
                });
            }
        });
        out
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        /// The other way round, for numbers from 2^-14 on.
        fn to_half(v: f32) -> u16 {
            let e = v.log2().floor() as i32;
            (((e + 15) as u16) << 10) + ((v / 2f32.powi(e) - 1.0) * 1024.0).round() as u16
        }
        #[test]
        fn ordinary_colours_come_through_hdr_unchanged() {
            let light = |v: u8| {
                let v = v as f32 / 255.0;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            // A screen on which ordinary white has 200 nits.
            let white = 2.5;
            let data: Vec<u8> = (1..=255u8).flat_map(|v| [v, 255 - v / 2, v].map(|v| to_half(light(v) * white)).into_iter().chain([0x3c00]).flat_map(u16::to_le_bytes)).collect();
            let out = map(&data, data.len(), 255, 1, white);
            for (i, p) in out.chunks_exact(4).enumerate() {
                let v = i as u8 + 1;
                assert_eq!(p, [v, 255 - v / 2, v, 255]);
            }
        }
        #[test]
        fn bright_light_keeps_its_hue_and_turns_white() {
            let red = |k: f32| one([k, 0.2 * k, 0.2 * k]);
            assert_eq!(red(1.0), [1.0, 0.2, 0.2]);
            let (two, twenty) = (red(2.0), red(20.0));
            assert!(two[0] == 1.0 && two[1] > 0.2 && two[1] < twenty[1] && twenty[1] < 1.0);
            assert_eq!(one([-0.5, 0.5, 0.0]), [0.0, 0.5, 0.0], "colours beyond the ordinary ones");
            assert_eq!(half(0x3c00), 1.0);
            assert_eq!(half(0xc000), -2.0);
        }
    }
}

const E_CHANGED_STATE: HRESULT = HRESULT(0x8000000Cu32 as i32);
