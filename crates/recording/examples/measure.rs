//! What a recording costs, with made-up pictures and made-up sound: `cargo run --profile fast -p mantel-recording --example measure`,
//! and with `-- background` what background recording costs, `-- hours` whether anything grows in it, or `-- looking`
//! how long it takes to look at it.
//! Nothing is captured and nothing is shown. The files go to a scratch folder and are deleted again.
use mantel_recording::clips::{self, Start};
use mantel_recording::flow::*;
use mantel_recording::footage::{Footage, Limits as Bounds, RATE};
use mantel_recording::gpu::{rect, Draw, Gpu, Picture};
use mantel_recording::mp4::Movie;
use mantel_recording::peek::Card;
use mantel_recording::play::Player;
use mantel_recording::read::{Form, From, Reader};
use mantel_recording::reel::{Job, Reel};
use mantel_recording::ring::Limits;
use mantel_recording::tape::Hear;
use mantel_recording::video::{Packet, Shape, SECOND};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc::channel, Arc};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessIoCounters, GetProcessTimes, IO_COUNTERS};

struct Made {
    size: (u32, u32),
    moves: bool,
    fps: u32,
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
        let (stop, moves, fps) = (self.stop.clone(), self.moves, self.fps as f64);
        std::thread::spawn(move || {
            let begun = Instant::now();
            for i in 1u32.. {
                if stop.load(Ordering::Relaxed) || (!moves && i > 1) {
                    break;
                }
                tell();
                std::thread::sleep((begun + Duration::from_secs_f64(i as f64 / fps)).saturating_duration_since(Instant::now()));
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
    let eyes = Made { size, moves, fps: 60, stop: stop.clone(), vram: vram.clone() };
    let plan = Plan { shape: Shape::fit(size.0, size.1, 60), hear: Hear { system: true, microphone: true }, bits: None, kind: D3D_DRIVER_TYPE_HARDWARE, card: false };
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

/// Bytes this process has written to disks and pipes.
fn written() -> f64 {
    let mut c = IO_COUNTERS::default();
    let _ = unsafe { GetProcessIoCounters(GetCurrentProcess(), &mut c) };
    c.WriteTransferCount as f64
}
/// Background recording, with the memory a third into it and at the end. The oldest footage goes all the time.
fn background(size: (u32, u32), fps: u32, moves: bool, seconds: u64, then: &dyn Fn(&Footage)) -> Result<()> {
    let dir = std::env::temp_dir().join(format!("mantel-recording-measure-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a scratch folder");
    let footage = Footage::open(&dir, Bounds { long: 25 * RATE, bytes: 2 << 30, floor: 1 << 30 }).expect("a new folder");
    let (tell, rx) = channel();
    let (say, news) = channel();
    let say = std::sync::Mutex::new(say);
    let (stop, vram) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU64::new(0)));
    let eyes = Made { size, moves, fps, stop: stop.clone(), vram: vram.clone() };
    let plan = Plan { shape: Shape::fit(size.0, size.1, fps), bits: Some(20_000_000), hear: Hear { system: true, microphone: false }, kind: D3D_DRIVER_TYPE_HARDWARE, card: true };
    let (before, to, f) = (private(), tell.clone(), footage.clone());
    let begun = Instant::now();
    let thread = std::thread::spawn(move || {
        let mut e = Engine::new(plan, Box::new(eyes), tell, Arc::new(move |n| drop(say.lock().unwrap().send(n))), now());
        e.take(Msg::Do(Do::Footage(Some(Footing { footage: f, wall: Box::new(|t| (t / 10_000) as u64) }))), now());
        run(e, rx);
    });
    let (s, t) = (stop.clone(), to.clone());
    let sound = std::thread::spawn(move || {
        for i in 0.. {
            if s.load(Ordering::Relaxed) {
                break;
            }
            let v: Vec<f32> = (0..960).map(|n| ((i * 480 + n / 2) as f32 * 0.05).sin() * 0.3).collect();
            let _ = t.send(Msg::Sound(0, now(), v));
            std::thread::sleep((begun + Duration::from_millis(10 * (i + 1) as u64)).saturating_duration_since(Instant::now()));
        }
    });
    std::thread::sleep(Duration::from_secs(seconds / 3));
    let (c, w, at, early) = (cpu(), written(), Instant::now(), private() - before);
    std::thread::sleep(Duration::from_secs(seconds - seconds / 3));
    let long = at.elapsed().as_secs_f64();
    let (share, disk, late) = ((cpu() - c) / long * 100.0, (written() - w) / long / 1e6, private() - before);
    let _ = to.send(Msg::Do(Do::End));
    let _ = thread.join();
    stop.store(true, Ordering::Relaxed);
    let _ = sound.join();
    let l = footage.list();
    let parts = footage.take(0, u64::MAX);
    let pictures: usize = parts.into_iter().map(|(_, mut f)| Movie::read(&mut f).expect("a whole file").samples[0].len()).sum();
    println!(
        "{}x{} {} in the background, {fps} asked: {share:.1} % of one core, {early:.0} MB private and {late:.0} MB at the end, {} MB on the card, {disk:.2} MB a second to the disk, {:.1} pictures a second, {:.1} Mbit/s, {} runs, {:.0} seconds kept",
        size.0,
        size.1,
        if moves { "moving" } else { "still" },
        vram.load(Ordering::Relaxed) >> 20,
        pictures as f64 / l.seconds(),
        l.bytes as f64 * 8e-6 / l.seconds(),
        l.sessions.len(),
        l.seconds()
    );
    for n in news.try_iter() {
        match n {
            News::NoCard => println!("  the card does not encode"),
            News::NoFootage(e) => println!("  it could not be written: {e}"),
            _ => {}
        }
    }
    then(&footage);
    drop(footage);
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

/// How long it takes to look at footage: a small and a large picture, and all of them in a row.
fn looking(f: &Footage) {
    let to = f.list().sessions.last().map_or(0, |s| s.to);
    let gpu = Gpu::new(D3D_DRIVER_TYPE_HARDWARE).expect("a card");
    let ms = |n: u32, what: &str, d: &dyn Fn(u64)| {
        let t = Instant::now();
        (0..n).for_each(|i| d(to / 7 * (i as u64 % 6) + RATE));
        println!("  {what}: {:.1} ms", t.elapsed().as_secs_f64() * 1000.0 / n as f64);
    };
    ms(6, "a small one, processor", &|at| drop(clips::picture(f, at, 240, Start::Key).unwrap()));
    ms(6, "a large one, processor", &|at| drop(clips::picture(f, at + RATE, 1400, Start::Exact).unwrap()));
    ms(6, "a piece of ten seconds", &|at| drop(clips::piece(f, at, at + 10 * RATE).unwrap()));
    ms(6, "a small one, card", &|at| {
        let p = clips::piece(f, at, at + 1).unwrap();
        Reader::small(From::Bytes(&p.bytes), &gpu, 240).unwrap().frame().unwrap().unwrap();
    });
    ms(6, "a large one, card", &|at| {
        let p = clips::piece(f, at + RATE, at + RATE + 1).unwrap();
        Reader::small(From::Bytes(&p.bytes), &gpu, 1400).unwrap().at(((at + RATE - p.from) * 1000 / 9) as i64).unwrap().unwrap();
    });
    let p = clips::piece(f, 0, 10 * RATE).unwrap();
    for (what, mut r) in [("card", Reader::small(From::Bytes(&p.bytes), &gpu, 1400).unwrap()), ("processor", p.pictures(Form::Nv12).unwrap())] {
        let (t, c, mut n) = (Instant::now(), cpu(), 0);
        while let Some(f) = r.frame().unwrap() {
            if what == "processor" {
                mantel_recording::store::shrink_nv12(&f.px, f.w, f.h, 1400);
            }
            n += 1;
        }
        let s = t.elapsed().as_secs_f64();
        println!("  in a row, {what}: {:.0} a second, {:.1} ms of the processor each", n as f64 / s, (cpu() - c) * 1000.0 / n as f64);
    }
    for (what, card) in [("card", Card::default()), ("processor", Card::none())] {
        let (t, c, was, mut n) = (Instant::now(), cpu(), private(), 0);
        let play = Player::new(f, 0, 1400, Arc::new(card), Arc::new(|| None), Arc::new(|| {}));
        let mut late = 0;
        while t.elapsed() < Duration::from_secs(12) {
            n += play.picture().is_some() as u32;
            late = late.max((t.elapsed().as_millis() as u64).saturating_sub(play.at() * 1000 / RATE));
            std::thread::sleep(Duration::from_millis(8));
        }
        let (c, most) = (cpu() - c, private() - was);
        drop(play);
        std::thread::sleep(Duration::from_secs(1));
        println!("  playing, {what}: {:.0} pictures a second, {:.0} % of one core, begun within {late} ms, {most:.0} MB more, and {:.0} MB after", n as f64 / 12.0, c / 12.0 * 100.0, private() - was);
    }
    let t = Instant::now();
    let n = p.sound().unwrap().len();
    println!("  sound of {} seconds: {:.1} ms", n / 96_000, t.elapsed().as_secs_f64() * 1000.0);
}

/// Eight hours of small made-up packets as fast as they can be written, with ten minutes kept: whether anything grows.
fn hours() {
    let dir = std::env::temp_dir().join(format!("mantel-recording-measure-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a scratch folder");
    let footage = Footage::open(&dir, Bounds { long: 600 * RATE, bytes: 2 << 30, floor: 1 << 30 }).expect("a new folder");
    let (hear, wall) = (Hear { system: true, microphone: false }, Box::new(|t| (t / 10_000) as u64));
    let mut reel = Reel::new(Job { footage: footage.clone(), size: (320, 180), fps: 10, hear, from: 0, wall, trouble: Box::new(|e| println!("{e}")) }).expect("a thread");
    reel.config(&[1, 2, 3]);
    let mut sound = 0;
    for minute in 0..8 * 60 {
        for i in minute * 600..(minute + 1) * 600 {
            let t = i * SECOND / 10;
            reel.video(&Arc::new(Packet { data: vec![7; 500], time: t, key: i % 20 == 0 }));
            while sound * 1024 * SECOND / 48_000 < t + SECOND / 5 {
                reel.sound(&(0, sound, Arc::from([1u8; 100].as_slice())));
                sound += 1;
            }
        }
        // It waits for the disk, as no real recording has to.
        let (say, hear) = channel();
        reel.cut((minute + 1) * 60 * SECOND - SECOND, Box::new(move |_| say.send(()).unwrap_or(())));
        reel.video(&Arc::new(Packet { data: vec![7; 500], time: (minute + 1) * 60 * SECOND - 1, key: true }));
        let _ = hear.recv_timeout(Duration::from_secs(10));
        if [10, 60, 240, 479].contains(&minute) {
            println!(
                "after {} minutes: {:.1} MB private, {:.0} seconds in {} videos, {} runs",
                minute + 1,
                private(),
                footage.list().seconds(),
                footage.take(0, u64::MAX).len(),
                footage.list().sessions.len()
            );
        }
    }
    reel.pause(8 * 3600 * SECOND);
    reel.finish().map(|t| t.join());
    drop(footage);
    let _ = std::fs::remove_dir_all(&dir);
}

fn main() -> Result<()> {
    if std::env::args().any(|a| a == "hours") {
        hours();
        return Ok(());
    }
    if std::env::args().any(|a| a == "looking") {
        background((3440, 1440), 60, true, 24, &looking)?;
        return background((3440, 1440), 144, true, 24, &looking);
    }
    if std::env::args().any(|a| a == "background") {
        for (fps, moves, seconds) in [(60, true, 90), (60, false, 60), (120, true, 45), (144, true, 45)] {
            background((3440, 1440), fps, moves, seconds, &|_| {})?;
        }
        return Ok(());
    }
    for size in [(2560, 1440), (3840, 2160)] {
        one(size, true, false)?;
        one(size, false, false)?;
        one(size, true, true)?;
        one(size, false, true)?;
    }
    Ok(())
}
