//! Paints the library into PNG files, without a window and with made-up pictures: `cargo run -p mantel-library --example library-pics -- <folder>`.
//! With `--measure` it scrolls through ten thousand of them and says what that takes.
use mantel_kit::compose::{Gfx, Painter};
use mantel_kit::shapes::color::{rgb, Color};
use mantel_kit::shapes::rect;
use mantel_kit::stage::Stage;
use mantel_kit::window::{title_area, App, Handle, Options};
use mantel_kit::*;
use mantel_library::model::{key, Can, Entry};
use mantel_library::time::local;
use mantel_library::window::{Do, Hands, Page, Shared, SIZE};
use mantel_protocol::files::{File, FileKind, Files, LATEST};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{Result, HSTRING};
use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, PeekMessageW, MSG, PM_REMOVE};

/// Afternoon of some day, wherever this runs.
fn now() -> u64 {
    let ms = 1_790_000_000_000;
    let minute = local(ms).1 as u64;
    ms + (24 * 60 + 16 * 60 + 20 - minute) * 60_000
}

/// Nobody is there to do anything.
struct Idle;
impl Hands for Idle {
    fn show(&self, _: &Entry) {}
    fn copy(&self, _: &Entry) {}
    fn copy_all(&self, _: Handle, _: Vec<PathBuf>) {}
    fn phone_takes(&self, _: usize) -> bool {
        true
    }
    fn to_phone(&self, _: Vec<PathBuf>) {}
    fn delete(&self, _: Vec<Arc<Entry>>) {}
    fn draw(&self, _: &str, _: &Entry) {}
    fn play(&self, _: &Entry) {}
    fn drag(&self, _: Handle, _: Vec<PathBuf>) {}
}

fn main() -> Result<()> {
    let arg = std::env::args().nth(1);
    let _drawing = system::prepare_thread()?;
    let scratch = std::env::temp_dir().join(format!("mantel-library-pics-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).expect("the folder can be made");
    let gfx = Gfx::new()?;
    let made = pictures(&gfx, &scratch)?;
    let done = if arg.as_deref() == Some("--measure") {
        drop(gfx);
        measure(&made)
    } else {
        let to = arg.map_or_else(|| PathBuf::from("target/pics"), PathBuf::from);
        std::fs::create_dir_all(&to).expect("the folder can be made");
        all(&gfx, &made, &to)
    };
    let _ = std::fs::remove_dir_all(&scratch);
    done
}

fn all(gfx: &std::rc::Rc<Gfx>, made: &[(PathBuf, u32, u32)], to: &Path) -> Result<()> {
    for dark in [true, false] {
        for scale in [1.0, 1.5] {
            let name = |what: &str| to.join(format!("library-{what}-{}-{:.0}.png", if dark { "dark" } else { "light" }, scale * 100.0));
            let shot = |what: &str, n: u64, st: &mut State, work: &dyn Fn(&mut Page, &mut State)| -> Result<()> {
                let (_, mut page) = page(made, n);
                let t = Tokens::new(dark, rgb(0x8b7cff));
                let paint = |page: &mut Page, st: &mut State| {
                    let o = Options { title: "Library".into(), ..Default::default() };
                    offscreen::picture(gfx, &t, st, SIZE, scale, now(), &|p| wall(p, dark), &mut |ui| {
                        let area = title_area(ui, SIZE, &o.title, &o.words, false, true);
                        page.view(ui, area)
                    })
                };
                paint(&mut page, st)?;
                work(&mut page, st);
                // Twice, because a picture that was asked for has to be painted once it is there.
                for _ in 0..3 {
                    paint(&mut page, st)?;
                    while !page.loader.idle() {
                        std::thread::sleep(Duration::from_millis(2));
                        page.loader.take();
                    }
                }
                let (px, _) = paint(&mut page, st)?;
                png(&name(what), (SIZE.0 * scale).ceil() as u32, (SIZE.1 * scale).ceil() as u32, &px)
            };
            let act = |p: &mut Page, st: &mut State, d: Do| p.act(Act { id: "x".into(), action: d, value: None }, st, Handle::default());
            shot("empty", 0, &mut State::default(), &|_, _| {})?;
            shot("few", 5, &mut State::default(), &|_, _| {})?;
            shot("many", 10_000, &mut State::default(), &|_, st| st.scroll_to("files", 2600.0))?;
            shot("chosen", 60, &mut State::default(), &|p, st| {
                for i in [59, 57, 56] {
                    p.menu("x".into(), Do::File(key("capture", i)), 0.0, 0.0);
                    p.act(Act { id: "x".into(), action: Do::Dismiss, value: None }, st, Handle::default());
                    st.go_to("files", 4, true);
                }
                // From the fourth on to the seventh, as with the Shift key.
                p.act(Act { id: "x".into(), action: Do::Grid, value: Some(Value::Span(1, 3)) }, st, Handle::default());
            })?;
            let large = |i: u64| move |p: &mut Page, st: &mut State| p.act(Act { id: "x".into(), action: Do::File(key("capture", i)), value: None }, st, Handle::default());
            shot("large", 60, &mut State::default(), &large(if dark { 59 } else { 58 }))?;
            if dark == (scale == 1.0) {
                shot("video", 60, &mut State::default(), &large(55))?;
                shot("menu", 60, &mut State::default(), &|p, _| p.menu("x".into(), Do::File(key("capture", 57)), 640.0, 260.0))?;
                shot("ask", 60, &mut State::default(), &|p, st| {
                    p.act(Act { id: "x".into(), action: Do::Grid, value: Some(Value::Span(1, 3)) }, st, Handle::default());
                    act(p, st, Do::Verb(mantel_library::window::Verb::Delete));
                })?;
                shot("search", 60, &mut State::default(), &|p, st| {
                    p.line = Line::new("yesterday video");
                    st.set_focus("search", true);
                    st.away = false;
                })?;
            }
        }
    }
    Ok(())
}

/// A module with this many files, all of them open in the window.
fn page(made: &[(PathBuf, u32, u32)], n: u64) -> (Arc<Shared>, Page) {
    let shared = Arc::new(Shared::default());
    let files: Vec<File> = (1..=n)
        .rev()
        .map(|i| {
            let (path, w, h) = &made[(i as usize * 7) % made.len()];
            // Every fifth is a video, which has a small picture beside it.
            let video = i % 5 == 0;
            let text = path.to_string_lossy().into_owned();
            // A few on each day.
            let back = n - i;
            let time = now() - (back / 11) * 86_400_000 - (back % 11) * 47 * 60_000;
            File {
                id: i,
                kind: if video { FileKind::Video } else { FileKind::Picture },
                path: text.clone(),
                thumb: video.then_some(text),
                name: format!("{} {i}", if video { "Recording" } else { "Capture" }),
                time,
                width: *w,
                height: *h,
                bytes: 100_000,
                seconds: video.then_some((i % 300) as f64 + 8.0),
            }
        })
        .collect();
    let mut m = shared.model.lock().unwrap();
    m.open(true);
    m.module("capture", Can { list: true, show: true, copy: true, delete: true, draw: true });
    m.latest("capture", Files { files: files.iter().take(LATEST).cloned().collect(), count: Some(n) });
    loop {
        let asks = m.asks();
        if asks.is_empty() {
            break;
        }
        for a in asks {
            let at = files.iter().position(|f| f.id == a.before).unwrap() + 1;
            m.page(&a, Some(Files { files: files[at..].iter().take(a.limit).cloned().collect(), count: None }));
        }
    }
    drop(m);
    let mut page = Page::new(shared.clone(), Arc::new(Idle));
    page.clock = now;
    (shared, page)
}

fn wall(p: &mut Painter, dark: bool) {
    let a = p.area();
    let (one, two) = if dark { (rgb(0x23304f), rgb(0x5a3a63)) } else { (rgb(0xcfe0f4), rgb(0xf1dccb)) };
    p.fill_gradient(a, 0.0, &[(0.0, one), (1.0, two)], false);
}

/// Pictures of different shapes, painted here and written as bitmap files.
fn pictures(gfx: &Gfx, to: &Path) -> Result<Vec<(PathBuf, u32, u32)>> {
    let sizes = [(1280, 800), (900, 640), (640, 900), (1600, 420), (1920, 1080), (300, 200), (420, 1900), (1000, 1000)];
    let tints = [0x3f6fd8, 0xe0874a, 0x2f9e7a, 0xb0517f, 0x7a62d9, 0x4b93a8];
    (0..sizes.len() * 3)
        .map(|i| {
            let ((w, h), tint) = (sizes[i % sizes.len()], rgb(tints[i % tints.len()]));
            let px = gfx.offscreen(w, h, 1.0, |p| scene(p, w as f32, h as f32, i, tint))?;
            let path = to.join(format!("{i}.bmp"));
            // A bitmap file: two headers, and the rows from the top because the height is negative.
            let mut out = b"BM".to_vec();
            for v in [54 + px.len() as u32, 0, 54, 40, w, (h as i32).wrapping_neg() as u32, 32 << 16 | 1, 0, 0, 0, 0, 0, 0] {
                out.extend(v.to_le_bytes());
            }
            out.extend(px);
            std::fs::write(&path, out).expect("the picture can be written");
            Ok((path, w, h))
        })
        .collect()
}
fn scene(p: &mut Painter, w: f32, h: f32, i: usize, tint: Color) {
    let pale = Color { r: 0.93, g: 0.94, b: 0.96, a: 1.0 };
    p.fill(rect(0.0, 0.0, w, h), 0.0, if i % 3 == 2 { rgb(0x1f2430) } else { pale });
    match i % 3 {
        0 => {
            p.fill_gradient(rect(0.0, 0.0, w, h), 0.0, &[(0.0, tint), (1.0, pale)], false);
            p.circle(w * 0.72, h * 0.3, w.min(h) * 0.13, Color::WHITE.alpha(0.85));
            p.circle(w * 0.2, h * 1.1, w.max(h) * 0.42, tint.alpha(0.55));
            p.circle(w * 0.8, h * 1.25, w.max(h) * 0.5, tint.alpha(0.7));
        }
        n => {
            let ink = if n == 2 { Color::WHITE.alpha(0.75) } else { rgb(0x2a2f3a).alpha(0.75) };
            p.fill(rect(0.0, 0.0, w, 44.0), 0.0, tint);
            let mut y = 80.0;
            let mut k = i;
            while y < h - 30.0 {
                p.fill(rect(40.0, y, (w - 80.0) * (0.35 + 0.13 * (k % 5) as f32), 10.0), 5.0, ink);
                (y, k) = (y + 26.0, (k * 3 + 1) % 101);
            }
            for b in 0..5 {
                let bar = h * (0.1 + 0.07 * ((b * 3 + i) % 5) as f32);
                p.fill(rect(w * 0.62 + b as f32 * w * 0.06, h * 0.75 - bar, w * 0.04, bar), 4.0, tint);
            }
        }
    }
}

fn png(to: &Path, w: u32, h: u32, bgra: &[u8]) -> Result<()> {
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let s = f.CreateStream()?;
        s.InitializeFromFilename(&HSTRING::from(to), GENERIC_WRITE.0)?;
        let e = f.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        e.Initialize(&s, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        e.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.unwrap();
        frame.Initialize(None)?;
        frame.SetSize(w, h)?;
        frame.SetPixelFormat(&mut GUID_WICPixelFormat32bppBGRA.clone())?;
        frame.WritePixels(h, w * 4, bgra)?;
        frame.Commit()?;
        e.Commit()?;
    }
    println!("{}", to.display());
    Ok(())
}

/// Bytes that belong to this program alone, in MB.
fn memory() -> usize {
    let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
    unsafe {
        let _ = GetProcessMemoryInfo(GetCurrentProcess(), &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, size_of_val(&m) as u32);
    }
    m.PrivateUsage >> 20
}
fn rest_for(time: Duration) {
    let end = Instant::now() + time;
    while Instant::now() < end {
        unsafe {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}
/// The same as in the window, down to the compositor, but nothing is on a screen.
fn measure(made: &[(PathBuf, u32, u32)]) -> Result<()> {
    let t = Tokens::new(true, rgb(0x8b7cff));
    for turn in 0..3 {
        let empty = memory();
        let gfx = Gfx::new()?;
        println!("#{turn}: the drawing alone {} -> {} MB", empty, memory());
        let start = Instant::now();
        let (shared, mut page) = page(made, 10_000);
        println!("#{turn}: ten thousand entries in {:.0} ms, {} -> {} MB", start.elapsed().as_secs_f32() * 1000.0, empty, memory());
        let (mut stage, mut st) = (Stage::new(&gfx)?, State::default());
        stage.resize(SIZE, 1.5, 8.0)?;
        let (mut worst, mut sum, mut passes, mut most) = (Duration::ZERO, Duration::ZERO, 0, 0);
        let first = Instant::now();
        for i in 0..150 {
            // Pages down as fast as it goes, and now and then a rest in which pictures arrive.
            st.scroll_to("files", i as f32 * 500.0);
            let rest = i % 10 == 9;
            loop {
                let start = Instant::now();
                stage.paint(&t, false, &mut st, now(), &mut |ui| {
                    let area = title_area(ui, SIZE, "Library", &Options::default().words, false, true);
                    page.view(ui, area)
                })?;
                let took = start.elapsed();
                if i > 0 {
                    (worst, sum, passes) = (worst.max(took), sum + took, passes + 1);
                }
                most = most.max(memory());
                if !rest || page.loader.idle() {
                    break;
                }
                rest_for(Duration::from_millis(5));
            }
            // As long as a frame lasts. The compositor gives old surfaces back only between messages.
            rest_for(Duration::from_millis(16));
        }
        let ms = |d: Duration| d.as_secs_f32() * 1000.0;
        println!(
            "   {passes} passes in {:.0} ms: {:.1} ms each, {:.1} ms at worst; pictures {} MB, all {most} MB at most",
            ms(first.elapsed()),
            ms(sum) / passes as f32,
            ms(worst),
            page.loader.bytes() >> 20
        );
        drop((stage, st, page));
        shared.model.lock().unwrap().open(false);
        drop((gfx, shared));
        // The threads that read end by themselves.
        rest_for(Duration::from_millis(300));
        println!("   closed: {} MB", memory());
    }
    Ok(())
}
