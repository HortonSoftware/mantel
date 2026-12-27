//! What a recording costs, with made-up pictures and made-up sound: `cargo run --profile fast -p mantel-recording --example measure`.
//! Nothing is captured and nothing is shown. The files go to a scratch folder and are deleted again.
use mantel_recording::flow::*;
use mantel_recording::gpu::{rect, Draw, Gpu, Picture};
use mantel_recording::mp4::Movie;
use mantel_recording::ring::Limits;
use mantel_recording::tape::Hear;
use mantel_recording::video::{Shape, SECOND};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc::channel, Arc};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

struct Made {
    size: (u32, u32),
    moves: bool,
    stop: Arc<AtomicBool>,
    vram: Arc<AtomicU64>,
}
struct Desk {
    pictures: Vec<Picture>,
    begun: i64,
    seen: i64,
    moves: bool,
    /// Room for what scrolls by.
    size: (u32, u32),
    adapter: IDXGIAdapter3,
    vram: Arc<AtomicU64>,
}
impl Eyes for Made {
    fn open(&mut self, gpu: &Gpu, tell: Arc<dyn Fn() + Send + Sync>) -> Result<Box<dyn Look>> {
        let (w, h) = self.size;
        // Lines of made-up text, twice as high as the screen, so that it can scroll by.
        let mut px = vec![245u8; (w * h * 2 * 4) as usize];
        let mut seed = 1u32;
        for line in 0..h * 2 / 24 {
            let mut x = 40;
            while x < w - 60 {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                for (dx, dy) in (0..9u32).flat_map(|dx| (0..13u32).map(move |dy| (dx, dy))) {
                    if (seed >> ((dx / 2 + dy / 3 * 4) % 29)) & 1 == 1 {
                        let at = (((line * 24 + 5 + dy) * w + x + dx) * 4) as usize;
                        px[at..at + 3].copy_from_slice(&[40, 30, 30]);
                    }
                }
                x += if seed.is_multiple_of(6) { 24 } else { 11 };
            }
        }
        let pictures = vec![gpu.load(w, h * 2, &px)?];
        let (stop, moves) = (self.stop.clone(), self.moves);
        std::thread::spawn(move || {
            let begun = Instant::now();
            for i in 1u32.. {
                if stop.load(Ordering::Relaxed) || (!moves && i > 1) {
                    break;
                }
                tell();
                std::thread::sleep((begun + Duration::from_secs_f64(i as f64 / 60.0)).saturating_duration_since(Instant::now()));
            }
        });
        let adapter = unsafe { gpu.device.cast::<IDXGIDevice>()?.GetAdapter()? }.cast()?;
        Ok(Box::new(Desk { pictures, begun: now(), seen: 0, moves, size: self.size, adapter, vram: self.vram.clone() }))
    }
}
impl Look for Desk {
    fn look(&mut self, _: &Gpu) -> Result<Option<i64>> {
        if self.seen != 0 && !self.moves {
            return Ok(None);
        }
        self.seen = now();
        let mut m = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        unsafe { self.adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut m)? };
        self.vram.fetch_max(m.CurrentUsage, Ordering::Relaxed);
        Ok(Some(self.seen))
    }
    fn draws(&self, s: Shape) -> Vec<Draw<'_>> {
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let y = if self.moves { ((self.seen - self.begun) as f32 / SECOND as f32 * 500.0).round() % h } else { 0.0 };
        vec![Draw { picture: &self.pictures[0], from: rect(0.0, y, w, h), to: rect(0.0, 0.0, s.w as f32, s.h as f32), white: 1.0 }]
    }
    fn gone(&self) -> bool {
        false
    }
}

fn cpu() -> f64 {
    let mut t = [FILETIME::default(); 4];
    let [a, b, k, u] = &mut t;
    unsafe {
        let _ = GetProcessTimes(GetCurrentProcess(), a, b, k, u);
    }
    [t[2], t[3]].iter().map(|f| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 1e7).sum()
}
fn private() -> f64 {
    let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
    unsafe {
        let _ = GetProcessMemoryInfo(GetCurrentProcess(), &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, size_of_val(&m) as u32);
    }
    m.PrivateUsage as f64 / 1048576.0
}

fn one(size: (u32, u32), moves: bool, replay: bool) -> Result<()> {
    const LONG: u64 = 12;
    let dir = std::env::temp_dir().join(format!("mantel-recording-measure-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a scratch folder");
    let (tell, rx) = channel();
    let (say, news) = channel();
    let say = std::sync::Mutex::new(say);
    let (stop, vram) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU64::new(0)));
    let eyes = Made { size, moves, stop: stop.clone(), vram: vram.clone() };
    let plan = Plan { shape: Shape::fit(size.0, size.1, 60), hear: Hear { system: true, microphone: true }, kind: D3D_DRIVER_TYPE_HARDWARE, card: false };
    let (before, to, d) = (private(), tell.clone(), dir.clone());
    let begun = Instant::now();
    let thread = std::thread::spawn(move || {
        let mut e = Engine::new(plan, Box::new(eyes), tell, Arc::new(move |n| drop(say.lock().unwrap().send(n))), now());
        if replay {
            e.take(Msg::Do(Do::Replay(Some(Limits { seconds: 60, bytes: 512 << 20 }))), now());
        } else {
            e.take(Msg::Do(Do::Record(Box::new(move || d.join("a.mp4")))), now());
        }
        run(e, rx);
    });
    // Sound as it comes from two devices.
    let (s, t) = (stop.clone(), to.clone());
    let sound = std::thread::spawn(move || {
        for i in 0.. {
            if s.load(Ordering::Relaxed) {
                break;
            }
            let v: Vec<f32> = (0..960).map(|n| ((i * 480 + n / 2) as f32 * 0.05).sin() * 0.3).collect();
            (0..2).for_each(|l| drop(t.send(Msg::Sound(l, now(), v.clone()))));
            std::thread::sleep((begun + Duration::from_millis(10 * (i + 1) as u64)).saturating_duration_since(Instant::now()));
        }
    });
    std::thread::sleep(Duration::from_secs(2));
    let (c, at) = (cpu(), Instant::now());
    std::thread::sleep(Duration::from_secs(LONG - 2));
    let share = (cpu() - c) / at.elapsed().as_secs_f64() * 100.0;
    let memory = private() - before;
    let _ = to.send(Msg::Do(Do::End));
    let _ = thread.join();
    stop.store(true, Ordering::Relaxed);
    let _ = sound.join();
    let card = loop {
        match news.recv_timeout(Duration::from_secs(5)) {
            Ok(News::Rolling { card }) => break card.to_string(),
            Ok(_) => {}
            Err(_) => break "?".into(),
        }
    };
    let what = format!("{}x{} {} {}", size.0, size.1, if moves { "moving" } else { "still" }, if replay { "replay" } else { "recording" });
    print!("{what}: {share:.1} % of one core, {memory:.0} MB private, {} MB on the card, encoded by the card: {card}", vram.load(Ordering::Relaxed) >> 20);
    std::thread::sleep(Duration::from_millis(300));
    if let Ok(mut f) = std::fs::File::open(dir.join("a.mp4")) {
        let bytes = f.metadata().map_or(0, |m| m.len());
        let m = Movie::read(&mut f).expect("a whole file");
        print!(", {:.1} pictures a second, {:.1} Mbit/s", m.samples[0].len() as f64 / m.seconds(), bytes as f64 * 8e-6 / m.seconds());
    }
    println!();
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

fn main() -> Result<()> {
    for size in [(2560, 1440), (3840, 2160)] {
        one(size, true, false)?;
        one(size, false, false)?;
        one(size, true, true)?;
        one(size, false, true)?;
    }
    Ok(())
}
