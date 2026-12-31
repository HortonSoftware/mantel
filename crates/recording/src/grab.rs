//! Pictures of a screen, a window or an area, with Windows Graphics Capture. A picture comes only when something has changed, and stays on
//! the graphics card all the way.
use crate::flow::{Eyes, Look};
use crate::gpu::{rect, Draw, Gpu, Picture, Rect};
use crate::video::{Shape, SECOND};
use mantel_capture::freeze::{handles, monitors, window_item, Monitor};
use mantel_capture::geom::Area;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use windows::core::*;
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Graphics::Capture::*;
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTOPRIMARY};
use windows::Win32::System::WinRT::Direct3D11::IDirect3DDxgiInterfaceAccess;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    /// The one that has the taskbar.
    Main,
    /// One other display. Unlike an area, it fits into the existing replay without stretching.
    Display(Area),
    /// Part of the desktop, or a whole screen. It can lie on several.
    Area(Area),
    /// By its handle.
    Window(isize),
}
impl Source {
    pub fn display(area: Area) -> Self {
        if (area.x, area.y) == (0, 0) {
            Self::Main
        } else {
            Self::Display(area)
        }
    }
    /// How large it is now.
    pub fn size(&self) -> Option<(u32, u32)> {
        let a = match self {
            Source::Main => monitors().first()?.screen.area,
            Source::Area(a) | Source::Display(a) => *a,
            Source::Window(w) => handles().into_iter().find(|h| h.0 == *w)?.1,
        };
        Some((a.w as u32, a.h as u32))
    }
}
/// Which screen is the main one now, and how large it is. It costs next to nothing.
pub fn main() -> Option<(isize, u32, u32)> {
    // SAFETY: plain numbers in and out.
    unsafe {
        let h = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let r = GetMonitorInfoW(h, &mut i).as_bool().then_some(i.rcMonitor)?;
        Some((h.0 as isize, (r.right - r.left) as u32, (r.bottom - r.top) as u32))
    }
}
/// A source, and how many pictures of it are wanted in a second.
pub struct Sight {
    pub source: Source,
    pub fps: u32,
}
impl Eyes for Sight {
    fn open(&mut self, gpu: &Gpu, tell: Arc<dyn Fn() + Send + Sync>) -> Result<Box<dyn Look>> {
        let all = monitors();
        let over = |a: Area| all.iter().filter_map(move |m| Some((m, common(m.screen.area, a)?))).collect::<Vec<_>>();
        let watch = |m: &Monitor, tell| Watch::new(gpu, &m.item()?, m.white, self.fps, tell);
        let eyes: Vec<(Watch, Place)> = match &self.source {
            Source::Main => {
                let m = all.first().ok_or_else(Error::empty)?;
                vec![(watch(m, tell)?, Place::Whole)]
            }
            Source::Display(area) => {
                let m = all.iter().find(|m| m.screen.area == *area).ok_or_else(Error::empty)?;
                vec![(watch(m, tell)?, Place::Whole)]
            }
            Source::Area(a) => {
                let parts = over(*a);
                let seen: i64 = parts.iter().map(|p| p.1.w as i64 * p.1.h as i64).sum();
                // A screen is asleep or being changed. Another part of the desktop must never be in its place.
                if seen < a.w as i64 * a.h as i64 / 2 {
                    return Err(Error::empty());
                }
                parts
                    .into_iter()
                    .map(|(m, c)| {
                        let part = |o: Area| rect((c.x - o.x) as f32, (c.y - o.y) as f32, c.w as f32, c.h as f32);
                        Ok((watch(m, tell.clone())?, Place::Part { from: part(m.screen.area), to: part(*a), of: (a.w as f32, a.h as f32) }))
                    })
                    .collect::<Result<_>>()?
            }
            Source::Window(w) => {
                let a = handles().into_iter().find(|h| h.0 == *w).map(|h| h.1);
                let on = a.and_then(|a| over(a).into_iter().max_by_key(|p| p.1.w as i64 * p.1.h as i64));
                vec![(Watch::new(gpu, &window_item(*w)?, on.and_then(|o| o.0.white), self.fps, tell)?, Place::Whole)]
            }
        };
        Ok(Box::new(Watches { all: eyes, ends: matches!(self.source, Source::Window(_)) }))
    }
}
fn common(a: Area, b: Area) -> Option<Area> {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let (w, h) = ((a.x + a.w).min(b.x + b.w) - x, (a.y + a.h).min(b.y + b.h) - y);
    (w > 0 && h > 0).then_some(Area { x, y, w, h })
}

/// Which part of a picture goes where.
pub enum Place {
    /// All of it, as large as fits, in the middle.
    Whole,
    Part {
        from: Rect,
        to: Rect,
        of: (f32, f32),
    },
}
impl Place {
    fn at(&self, w: f32, h: f32, shape: Shape) -> (Rect, Rect) {
        let (sw, sh) = (shape.w as f32, shape.h as f32);
        match self {
            Place::Whole => {
                // The one line that an odd size has too much is left out, instead of making all of it a little blurred.
                let k = if w - sw <= 1.0 && h - sh <= 1.0 { 1.0 } else { (sw / w).min(sh / h) };
                let (tw, th) = ((w * k).min(sw), (h * k).min(sh));
                let middle = |a: f32, b: f32| ((a - b) / 4.0).floor() * 2.0;
                (rect(0.0, 0.0, tw / k, th / k), rect(middle(sw, tw), middle(sh, th), tw, th))
            }
            Place::Part { from, to, of } => {
                let (kx, ky) = (sw / of.0, sh / of.1);
                let k = |k: f32| if (k - 1.0).abs() < 0.01 { 1.0 } else { k };
                let (kx, ky) = (k(kx), k(ky));
                (*from, rect(to.x * kx, to.y * ky, to.w * kx, to.h * ky))
            }
        }
    }
}

struct Watches {
    all: Vec<(Watch, Place)>,
    ends: bool,
}
impl Look for Watches {
    fn look(&mut self, gpu: &Gpu) -> Result<Option<i64>> {
        // A screen that was unplugged or switched off never gives a picture again, not even when it is back. It has to be opened anew.
        if !self.ends && self.closed() {
            return Err(Error::empty());
        }
        let mut newest = None;
        for (w, _) in &mut self.all {
            newest = newest.max(w.look(gpu)?);
        }
        // The first picture has to be complete.
        Ok(newest.filter(|_| self.all.iter().all(|w| w.0.now.is_some())))
    }
    fn draws(&self, shape: Shape) -> Vec<Draw<'_>> {
        let one = |(w, place): &'_ (Watch, Place)| -> Option<(Rect, Rect, f32)> {
            let n = w.now.as_ref()?;
            let (from, to) = place.at(n.w, n.h, shape);
            Some((from, to, w.white))
        };
        self.all.iter().filter_map(|w| one(w).map(|(from, to, white)| Draw { picture: &w.0.now.as_ref().unwrap().picture, from, to, white })).collect()
    }
    fn gone(&self) -> bool {
        self.ends && self.closed()
    }
}
impl Watches {
    fn closed(&self) -> bool {
        self.all.iter().any(|w| w.0.closed.load(Ordering::Relaxed))
    }
}

/// The picture that is seen now. The frame has to be kept, because its texture goes back to Windows with it.
struct Now {
    picture: Picture,
    _frame: Direct3D11CaptureFrame,
    w: f32,
    h: f32,
}
pub struct Watch {
    direct: IDirect3DDevice,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    item: GraphicsCaptureItem,
    format: DirectXPixelFormat,
    size: SizeInt32,
    white: f32,
    now: Option<Now>,
    closed: Arc<AtomicBool>,
}
/// One picture is seen, one is being drawn, and one comes.
const FRAMES: i32 = 3;

impl Watch {
    pub fn new(gpu: &Gpu, item: &GraphicsCaptureItem, white: Option<f32>, fps: u32, tell: Arc<dyn Fn() + Send + Sync>) -> Result<Watch> {
        let direct = gpu.direct()?;
        let format = if white.is_some() { DirectXPixelFormat::R16G16B16A16Float } else { DirectXPixelFormat::B8G8R8A8UIntNormalized };
        let size = item.Size()?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&direct, format, FRAMES, size)?;
        let session = pool.CreateCaptureSession(item)?;
        // Older versions of Windows know only some of these. The pointer belongs in a video, the yellow border does not.
        let _ = session.SetIsCursorCaptureEnabled(true);
        let _ = session.SetIsBorderRequired(false);
        // Screens with 144 pictures in a second and more need not wake anybody for each, unless that is what is wanted.
        let _ = session.SetMinUpdateInterval(TimeSpan { Duration: SECOND / (fps as i64 * 2).max(100) });
        let closed = Arc::new(AtomicBool::new(false));
        let (c, t) = (closed.clone(), tell.clone());
        item.Closed(&TypedEventHandler::new(move |_, _| {
            c.store(true, Ordering::Relaxed);
            t();
            Ok(())
        }))?;
        pool.FrameArrived(&TypedEventHandler::new(move |_, _| {
            tell();
            Ok(())
        }))?;
        let w = Watch { direct, pool, session, item: item.clone(), format, size, white: white.unwrap_or(1.0), now: None, closed };
        w.session.StartCapture()?;
        Ok(w)
    }
    /// All about one item, for the tests and the examples.
    pub fn whole(self) -> Box<dyn Look> {
        Box::new(Watches { all: vec![(self, Place::Whole)], ends: true })
    }
    fn look(&mut self, gpu: &Gpu) -> Result<Option<i64>> {
        if gpu.lost() {
            return Err(Error::empty());
        }
        let mut newest = None;
        while let Ok(f) = self.pool.TryGetNextFrame() {
            newest = Some(f);
        }
        let Some(frame) = newest else { return Ok(None) };
        let size = frame.ContentSize()?;
        let at = frame.SystemRelativeTime()?.Duration;
        let texture: ID3D11Texture2D = unsafe { frame.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()? };
        let picture = gpu.wrap(texture)?;
        // While a window grows, more of it is known than the picture has room for.
        let (w, h) = ((size.Width.max(1) as u32).min(picture.w) as f32, (size.Height.max(1) as u32).min(picture.h) as f32);
        self.now = Some(Now { picture, _frame: frame, w, h });
        if size != self.size && size.Width > 0 && size.Height > 0 {
            self.size = size;
            self.pool.Recreate(&self.direct, self.format, FRAMES, size)?;
        }
        Ok(Some(at))
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        self.now = None;
        let _ = self.session.Close();
        let _ = self.pool.Close();
        // The item can live on, and with it who listens.
        let _ = &self.item;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::{self, Do, Engine, Msg, News, Plan};
    use crate::read::tests::Folder;
    use crate::read::{Form, Reader};
    use crate::tape::Hear;
    use std::sync::{mpsc::channel, Mutex};
    use std::time::{Duration, Instant};
    use windows::Win32::Graphics::Direct3D::*;
    use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, PeekMessageW, MSG, PM_REMOVE};
    use windows_numerics::Vector2;

    #[test]
    fn the_main_screen_is_the_one_that_is_recorded() {
        // Without a screen neither knows one.
        assert_eq!(main().map(|m| (m.1, m.2)), Source::Main.size());
    }
    #[test]
    fn pictures_go_where_they_belong() {
        let s = Shape { w: 1920, h: 1080, fps: 60 };
        assert_eq!(Place::Whole.at(1920.0, 1080.0, s), (rect(0.0, 0.0, 1920.0, 1080.0), rect(0.0, 0.0, 1920.0, 1080.0)));
        assert_eq!(Place::Whole.at(1921.0, 1081.0, s).0, rect(0.0, 0.0, 1920.0, 1080.0), "an odd window stays sharp");
        // A window that became narrower, and one that became larger.
        assert_eq!(Place::Whole.at(960.0, 1080.0, s).1, rect(480.0, 0.0, 960.0, 1080.0));
        assert_eq!(Place::Whole.at(3840.0, 1080.0, s).1, rect(0.0, 270.0, 1920.0, 540.0));
        let p = Place::Part { from: rect(100.0, 0.0, 1000.0, 800.0), to: rect(200.0, 0.0, 1000.0, 800.0), of: (1200.0, 801.0) };
        assert_eq!(p.at(2560.0, 1440.0, Shape { w: 1200, h: 800, fps: 60 }).1, rect(200.0, 0.0, 1000.0, 800.0));
        assert_eq!(common(Area { x: 0, y: 0, w: 100, h: 100 }, Area { x: 100, y: 0, w: 10, h: 10 }), None);
    }

    struct Tree(GraphicsCaptureItem);
    impl Eyes for Tree {
        fn open(&mut self, gpu: &Gpu, tell: Arc<dyn Fn() + Send + Sync>) -> Result<Box<dyn Look>> {
            Ok(Watch::new(gpu, &self.0, None, 60, tell)?.whole())
        }
    }
    /// Windows closes a capture when its screen goes away. Here only the word of it is made up.
    #[test]
    fn a_screen_that_was_closed_has_to_be_opened_anew_and_a_window_ends() {
        let _drawing = mantel_kit::system::prepare_thread().unwrap();
        let gfx = mantel_kit::compose::Gfx::new().unwrap();
        let root = gfx.compositor.CreateContainerVisual().unwrap();
        root.SetSize(Vector2 { X: 64.0, Y: 64.0 }).unwrap();
        let gpu = Gpu::new(D3D_DRIVER_TYPE_WARP).unwrap();
        for ends in [false, true] {
            let w = Watch::new(&gpu, &GraphicsCaptureItem::CreateFromVisual(&root).unwrap(), None, 60, Arc::new(|| {})).unwrap();
            let closed = w.closed.clone();
            let mut all = Watches { all: vec![(w, Place::Whole)], ends };
            assert!(all.look(&gpu).is_ok() && !all.gone());
            closed.store(true, Ordering::Relaxed);
            assert_eq!((all.look(&gpu).is_err(), all.gone()), (!ends, ends));
        }
    }
    /// The real way of the pictures, only that they are of something that is on no screen.
    #[test]
    fn what_windows_draws_ends_up_in_the_file() {
        let _drawing = mantel_kit::system::prepare_thread().unwrap();
        let gfx = mantel_kit::compose::Gfx::new().unwrap();
        let c = &gfx.compositor;
        let root = c.CreateContainerVisual().unwrap();
        root.SetSize(Vector2 { X: 320.0, Y: 180.0 }).unwrap();
        let colour = |r, g, b| c.CreateColorBrushWithColor(windows::UI::Color { A: 255, R: r, G: g, B: b }).unwrap();
        let v = c.CreateSpriteVisual().unwrap();
        v.SetSize(Vector2 { X: 320.0, Y: 180.0 }).unwrap();
        v.SetBrush(&colour(255, 0, 0)).unwrap();
        root.Children().unwrap().InsertAtTop(&v).unwrap();
        let item = GraphicsCaptureItem::CreateFromVisual(&root).unwrap();
        let dir = Folder::new("windows");
        let (tell, rx) = channel();
        let (say, news) = channel();
        let say = Mutex::new(say);
        let plan = Plan { shape: Shape { w: 320, h: 180, fps: 60 }, hear: Hear::default(), bits: None, kind: D3D_DRIVER_TYPE_WARP, card: false };
        let path = dir.0.join("a.mp4");
        let (to, name) = (tell.clone(), path.clone());
        let thread = std::thread::spawn(move || {
            let mut e = Engine::new(plan, Box::new(Tree(item)), tell, Arc::new(move |n| say.lock().unwrap().send(n).unwrap()), flow::now());
            e.take(Msg::Do(Do::Record(Box::new(move || name.clone()))), flow::now());
            flow::run(e, rx);
        });
        let wait = |ms| {
            let end = Instant::now() + Duration::from_millis(ms);
            while Instant::now() < end {
                let mut m = MSG::default();
                while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() } {
                    unsafe { DispatchMessageW(&m) };
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        wait(700);
        v.SetBrush(&colour(0, 0, 255)).unwrap();
        wait(700);
        to.send(Msg::Do(Do::End)).unwrap();
        thread.join().unwrap();
        while !matches!(news.recv_timeout(Duration::from_secs(5)).unwrap(), News::Made(_)) {}
        let mut r = Reader::video(&path, Form::Colours).unwrap();
        let all: Vec<_> = std::iter::from_fn(|| r.frame().unwrap()).collect();
        let at = |f: &crate::read::Frame| {
            let p = &f.px[(90 * 320 + 160) * 4..];
            [p[2], p[1], p[0]].map(|v| v > 128)
        };
        let blue = all.iter().position(|f| at(f) == [false, false, true]).unwrap();
        assert!(blue > 0 && at(&all[0]) == [true, false, false]);
        assert!((0.1..1.2).contains(&(all[blue].time as f64 / SECOND as f64)), "{}", all[blue].time);
        println!("{} pictures, blue at {}", all.len(), all[blue].time);
    }
}
