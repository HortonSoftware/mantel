//! Every state as a PNG file, from a made-up desktop: `cargo run -p mantel-recording --example recording-pics -- <folder>`. It opens no window,
//! records nothing real and makes no sound. With `timeline` after the folder, only the pictures of the timeline are made. What the bar shows is written as `items-*.json`, and drawn by
//! `mantel --render module out.png items=<file>`, or `module-grown`, `modules` and `modules-low` in place of `module`.
use mantel_capture::freeze::Grab;
use mantel_capture::front::Front;
use mantel_capture::geom::*;
use mantel_capture::overlay::session;
use mantel_capture::session::{Do as Choose, Hear};
use mantel_capture::shots::{Picture, Shot, Shots};
use mantel_capture::{png, store::now};
use mantel_kit::compose::{Align, Gfx, Painter, TextStyle};
use mantel_kit::shapes::color::{rgb, Color};
use mantel_kit::shapes::rect;
use mantel_kit::stage::Stage;
use mantel_kit::window::{title_area, App};
use mantel_kit::{offscreen, system, Contrast, Key, Mods, State, Tokens};
use mantel_protocol::json;
use mantel_recording::footage::{Footage, Kind as Sort, Limits, Mark, RATE};
use mantel_recording::gpu::{rect as at, Draw, Gpu};
use mantel_recording::live::{add, lock, Back, Background, Face, Going, Settings};
use mantel_recording::module::items;
use mantel_recording::mp4::*;
use mantel_recording::peek::Card;
use mantel_recording::reel::{Job, Reel};
use mantel_recording::sound::Which;
use mantel_recording::store::Store;
use mantel_recording::tape::{create, Hear as Sounds};
use mantel_recording::timeline;
use mantel_recording::trimmer::{Page, Saving};
use mantel_recording::video::*;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Graphics::Capture::GraphicsCaptureItem;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, PeekMessageW, MSG, PM_REMOVE};
use windows::UI::Composition::ContainerVisual;

const NONE: Mods = Mods { shift: false, ctrl: false, alt: false, repeat: false };

fn main() -> Result<()> {
    let to = std::env::args().nth(1).map_or_else(|| PathBuf::from("target/pics"), PathBuf::from);
    std::fs::create_dir_all(&to).expect("the folder can be made");
    let _drawing = system::prepare_thread()?;
    let gfx = Gfx::new()?;
    if std::env::args().nth(2).is_some_and(|a| a == "timeline") {
        return lines(&gfx, &to);
    }
    for (look, dark) in [("dark", true), ("light", false)] {
        for scale in [1.0, 1.5] {
            choosing(&gfx, &to, &format!("{look}-{:.0}", scale * 100.0), dark, scale)?;
        }
    }
    let dir = std::env::temp_dir().join(format!("mantel-recording-pics-{}", std::process::id()));
    let store = Mutex::new(Store::open(&dir).expect("a scratch folder"));
    let mut last = 0;
    for name in ["Recording 2026-03-09 at 3.12.40 PM", "Recording 2026-03-09 at 4.00.05 PM"] {
        let path = dir.join(format!("{name}.mp4"));
        video(&gfx, &path)?;
        last = add(&store, &path).expect("the video is whole");
    }
    bar(&to, &lock(&store), last);
    let path = {
        let s = lock(&store);
        s.get(last).map(|e| s.path(e)).unwrap_or_default()
    };
    for (look, dark) in [("dark", true), ("light", false)] {
        for scale in [1.0, 1.5] {
            trimming(&gfx, &to, &format!("{look}-{:.0}", scale * 100.0), &path, dark, scale)?;
        }
    }
    playing(&gfx, &to, &path)?;
    lines(&gfx, &to)?;
    // The small pictures of the bar are in there, so it stays until they are drawn.
    println!("scratch {}", dir.display());
    Ok(())
}

fn tokens(dark: bool) -> Tokens {
    Tokens::new(dark, if dark { rgb(0x8b7cff) } else { rgb(0x2f6fe0) })
}
fn wait(t: Duration) {
    let end = Instant::now() + t;
    while Instant::now() < end {
        unsafe {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
        }
        std::thread::sleep(Duration::from_millis(4));
    }
}
/// What the compositor makes of a tree.
fn seen(root: &ContainerVisual) -> Result<Picture> {
    let item = GraphicsCaptureItem::CreateFromVisual(root)?;
    let b = Grab::new(D3D_DRIVER_TYPE_WARP)?;
    let g = b.begin(&item, None)?;
    wait(Duration::from_millis(60));
    let (w, h, bgra) = b.finish(g)?;
    Ok(Picture { w, h, bgra })
}
fn keep(to: &Path, name: &str, p: &Picture) -> Result<()> {
    std::fs::write(to.join(format!("{name}.png")), png::encode(p)?).expect("the picture can be written");
    println!("{name}");
    Ok(())
}

/// Notes in front of a wallpaper, and a boat that sails by as time goes on.
fn desktop(p: &Painter, w: f32, h: f32, dark: bool, t: f32) {
    let back = if dark { [0x15203f, 0x4b2f6b, 0xc0607a] } else { [0x9cc9f0, 0xd8dcf5, 0xf6d3b8] };
    p.fill_gradient(rect(0.0, 0.0, w, h), 0.0, &[(0.0, rgb(back[0])), (0.55, rgb(back[1])), (1.0, rgb(back[2]))], false);
    p.circle(w * 0.78, h * 0.30, h * 0.12, rgb(0xffd08a).alpha(0.8));
    p.fill(rect(0.0, h * 0.72, w, h * 0.28), 0.0, rgb(back[0]).alpha(0.75));
    let x = w * (0.08 + 0.8 * t);
    p.polygon(&[(x - 50.0, h * 0.72), (x + 50.0, h * 0.72), (x + 34.0, h * 0.76), (x - 34.0, h * 0.76)], 3.0, rgb(0xf4ede1));
    p.polygon(&[(x, h * 0.54), (x + 40.0, h * 0.71), (x, h * 0.71)], 2.0, Color::WHITE);
    let r = rect(w * 0.12, h * 0.12, w * 0.34, h * 0.48);
    let (paper, ink) = if dark { (rgb(0x1e2029), rgb(0xe6e7ee)) } else { (rgb(0xfcfcfe), rgb(0x20232c)) };
    p.fill(r.inset(-9.0, -9.0).offset(0.0, 5.0), 16.0, Color::BLACK.alpha(0.14));
    p.fill(r, 8.0, paper);
    for (i, s) in ["Notes", "The harbour was quiet at noon.", "Three boats came in before the rain,", "and the fourth was seen at 4:00 PM.", "Bring the blue rope and two lamps."].iter().enumerate() {
        let (size, weight) = if i == 0 { (22.0, 700) } else { (14.0, 400) };
        p.text(s, rect(r.x + 22.0, r.y + 18.0 + i as f32 * 30.0, r.w - 30.0, 30.0), TextStyle { size, weight, align: Align::Left, color: ink, wrap: false });
    }
}

fn choosing(gfx: &Rc<Gfx>, to: &Path, name: &str, dark: bool, scale: f32) -> Result<()> {
    let size = area(0, 0, (1280.0 * scale) as i32, (800.0 * scale) as i32);
    let window = Area::touched(rect(1280.0 * 0.12, 800.0 * 0.12, 1280.0 * 0.34, 800.0 * 0.48).scale(scale));
    let new = || -> Result<Front> {
        let bgra = gfx.offscreen(size.w as u32, size.h as u32, scale, |p| desktop(p, 1280.0, 800.0, dark, 0.7))?;
        let mut s = session(gfx, Shots::new(vec![Shot { screen: Screen { area: size, scale }, bgra }]), vec![window], ((700.0 * scale) as i32, (300.0 * scale) as i32));
        s.record = Some(Hear { system: true, microphone: false });
        Front::new(gfx, s, tokens(dark), true)
    };
    let px = |v: f32| (v * scale) as i32;
    let save = |f: &mut Front, what: &str| -> Result<()> {
        f.refresh()?;
        wait(Duration::from_millis(900));
        keep(to, &format!("{what}-{name}"), &seen(&f.scenes[0].root)?)
    };
    let mut f = new()?;
    f.session.pick(Choose::Mode, 1);
    f.moved(px(300.0), px(250.0), NONE);
    save(&mut f, "choose-window")?;
    f.down(px(300.0), px(250.0), NONE);
    f.up(px(300.0), px(250.0), NONE);
    save(&mut f, "window-chosen")?;
    let mut f = new()?;
    f.down(px(620.0), px(180.0), NONE);
    f.moved(px(1180.0), px(640.0), NONE);
    f.up(px(1180.0), px(640.0), NONE);
    f.refresh()?;
    let (x, y) = f.button("microphone").expect("there is a switch for the microphone");
    f.moved(x, y, NONE);
    f.down(x, y, NONE);
    f.up(x, y, NONE);
    f.moved(x + 1, y, NONE);
    f.hurry();
    save(&mut f, "area-chosen")
}

/// Twelve seconds of the boat.
fn video(gfx: &Gfx, path: &Path) -> Result<()> {
    let gpu = Gpu::new(D3D_DRIVER_TYPE_WARP)?;
    let mut line = Line::new(|t| Encoder::processor(&gpu, Shape { w: 1280, h: 720, fps: 30 }, t))?;
    for i in 0..120 {
        let px = gfx.offscreen(1280, 720, 1.0, |p| desktop(p, 1280.0, 720.0, true, i as f32 / 120.0))?;
        let picture = gpu.load(1280, 720, &px)?;
        let whole = at(0.0, 0.0, 1280.0, 720.0);
        line.put(&gpu, Input::Draws(&[Draw { picture: &picture, from: whole, to: whole, white: 1.0 }]), i * SECOND / 10, i % 20 == 0)?;
    }
    let (packets, config) = line.end()?;
    let mut w = Writer::new(create(path).expect("a new file"), vec![Track { kind: Kind::Video { w: 1280, h: 720 }, name: "Screen".into(), config, main: true }]).expect("room for it");
    let mut v = Part::new(0);
    packets.iter().for_each(|p| v.add(&p.data, 9000, p.key));
    w.add(&[v]).and_then(|()| w.finish()).expect("room for it");
    Ok(())
}

fn bar(to: &Path, store: &Store, last: u64) {
    let heard = |microphone, paused, lost, silent| Some(Going { since: now() - 83_000, paused, lost, hear: Sounds { system: true, microphone }, silent });
    let going = |paused, lost, silent| heard(silent == Some(Which::Microphone), paused, lost, silent);
    let on = Settings { replay: true, ..Settings::default() };
    let back = Background { on: true, ..Background::default() };
    let states = [
        ("ready", Face::default()),
        ("replay", Face { replay: true, settings: on, ..Face::default() }),
        ("recording", Face { going: going(None, false, None), ..Face::default() }),
        ("microphone", Face { going: heard(true, None, false, None), ..Face::default() }),
        ("microphone-paused", Face { going: heard(true, Some(83_000), false, None), ..Face::default() }),
        ("paused", Face { going: going(Some(83_000), false, None), ..Face::default() }),
        ("no-microphone", Face { going: going(None, false, Some(Which::Microphone)), ..Face::default() }),
        ("lost", Face { going: going(None, true, None), ..Face::default() }),
        ("saved", Face { saved: Some(last), ..Face::default() }),
        ("disk-full", Face { saved: Some(last), trouble: Some("The disk is full, so the recording has ended.".into()), ..Face::default() }),
        ("background", Face { background: back.clone(), back: Back::Runs, kept: Some(110), ..Face::default() }),
        ("background-microphone", Face { background: Background { microphone: true, ..back.clone() }, back: Back::Runs, kept: Some(110), going: going(None, false, None), ..Face::default() }),
        ("background-paused", Face { background: back.clone(), back: Back::Paused, kept: Some(35), ..Face::default() }),
        ("background-full", Face { background: back, back: Back::Full, kept: Some(4), ..Face::default() }),
        ("no-card", Face { no_card: true, settings: on, ..Face::default() }),
    ];
    for (name, f) in states {
        let v = json!({ "id": "recording", "name": "Recording", "items": items(&f, store, true) });
        std::fs::write(to.join(format!("items-{name}.json")), v.to_string()).expect("it can be written");
    }
}

fn page(path: &Path) -> Page {
    let p = Page::new(path, (1280, 720), 12.0, Box::new(|_, _, _| {}), Box::new(|| {}));
    Page::read(path, 12.0, &p.brought, || {}).expect("the video can be read");
    p
}
const WORDS: [&str; 4] = ["Minimise", "Maximise", "Restore", "Close"];
fn trimming(gfx: &Rc<Gfx>, to: &Path, name: &str, path: &Path, dark: bool, scale: f32) -> Result<()> {
    let t = tokens(dark);
    let size = mantel_recording::trimmer::SIZE;
    let back = |p: &mut Painter| p.fill(rect(0.0, 0.0, size.0, size.1), 0.0, if dark { rgb(0x202024) } else { rgb(0xf4f4f6) });
    let words = WORDS.map(String::from);
    let mut one = page(path);
    let save = |what: &str, one: &mut Page, st: &mut State| -> Result<()> {
        let view = &mut |ui: &mut mantel_kit::Ui<_>| {
            let a = title_area(ui, size, "Recording 2026-03-09 at 4.00.05 PM", &words, false, true);
            one.draw(ui, a);
        };
        let (bgra, _) = offscreen::picture(gfx, &t, st, size, scale, 0, &back, view)?;
        keep(to, &format!("{what}-{name}"), &Picture { w: (size.0 * scale).ceil() as u32, h: (size.1 * scale).ceil() as u32, bgra })
    };
    let mut st = State::default();
    save("trim", &mut one, &mut st)?;
    one.part.cut = mantel_recording::trim::Cut::near(2.6, 8.4, 12.0);
    one.part.at = 5.0;
    save("trim-part", &mut one, &mut st)?;
    one.brought.tell(Saving::Now);
    save("trim-saving", &mut one, &mut st)?;
    one.brought.tell(Saving::Failed("It could not be saved: There is not enough space on the disk. (os error 112)".into()));
    save("trim-failed", &mut one, &mut st)
}

/// The window as the compositor puts it together, with the real video in it, which stands at another place than the picture under it.
fn playing(gfx: &Rc<Gfx>, to: &Path, path: &Path) -> Result<()> {
    let (t, size) = (tokens(true), mantel_recording::trimmer::SIZE);
    let mut p = page(path);
    p.silent = true;
    let mut stage = Stage::new(gfx)?;
    stage.resize(size, 1.0, 8.0)?;
    stage.root.SetSize(windows_numerics::Vector2 { X: size.0, Y: size.1 })?;
    let words = WORDS.map(String::from);
    let mut st = State::default();
    let mut paint = |p: &mut Page| -> Result<()> {
        stage.paint(&t, false, &mut st, 0, &mut |ui| {
            let a = title_area(ui, size, "Recording 2026-03-09 at 4.00.05 PM", &words, false, true);
            p.draw(ui, a);
        })?;
        p.guests(gfx, &stage.guests, 1.0);
        Ok(())
    };
    paint(&mut p)?;
    wait(Duration::from_millis(1500));
    // As if the space bar had been pressed: it plays without a sound.
    p.key(Key::Space, NONE, &mut State::default(), mantel_kit::window::Handle::default());
    for _ in 0..40 {
        wait(Duration::from_millis(50));
        paint(&mut p)?;
    }
    println!("after two seconds of playing it stands at {:.2}", p.part.at);
    keep(to, "trim-playing", &seen(&stage.root)?)?;
    p.closed();
    Ok(())
}

/// Footage of the boat: from when on, how many seconds, how large, and how many seconds are between two pictures.
type Run = (u64, i64, (u32, u32), f64);
fn footage(gfx: &Gfx, dir: &Path, runs: &[Run], marks: &[(f64, Sort)]) -> Result<Footage> {
    std::fs::create_dir_all(dir).expect("a scratch folder");
    let f = Footage::open(dir, Limits { long: u64::MAX, bytes: u64::MAX, floor: 0 }).expect("a scratch folder");
    let gpu = Gpu::new(D3D_DRIVER_TYPE_WARP)?;
    let (all, mut sailed) = (runs.iter().map(|r| r.1).sum::<i64>() as f64, 0.0);
    for &(start, seconds, (w, h), every) in runs {
        let hear = Sounds { system: false, microphone: false };
        let mut reel =
            Reel::new(Job { footage: f.clone(), size: (w, h), fps: 30, hear, from: 0, wall: Box::new(move |t| start + t as u64 / 10_000), trouble: Box::new(|e| panic!("{e}")) }).expect("room for it");
        let mut line = Line::new(|t| Encoder::processor(&gpu, Shape { w, h, fps: 30 }, t))?;
        let whole = at(0.0, 0.0, w as f32, h as f32);
        for i in 0..(seconds as f64 / every).ceil() as i64 {
            let t = i as f64 * every;
            let k = w as f32 / 1280.0;
            let px = gfx.offscreen(w, h, k, |p| desktop(p, w as f32 / k, h as f32 / k, true, ((sailed + t) / all) as f32))?;
            let picture = gpu.load(w, h, &px)?;
            line.put(&gpu, Input::Draws(&[Draw { picture: &picture, from: whole, to: whole, white: 1.0 }]), (t * SECOND as f64) as i64, every > 1.0 || i % 20 == 0)?;
        }
        let (packets, config) = line.end()?;
        reel.config(&config);
        packets.into_iter().for_each(|p| reel.video(&Arc::new(p)));
        reel.pause(seconds * SECOND);
        reel.finish().expect("room for it").join().expect("it is written");
        sailed += seconds as f64;
    }
    let list = mantel_recording::span::Span::new(f.list());
    for (part, kind) in marks {
        f.mark(Mark::new(*kind, 0, None), list.place((list.long as f64 * part) as u64)).expect("room for it");
    }
    Ok(f)
}
/// A window with it, in which nothing can be heard.
fn timeline_of(f: &Footage) -> timeline::Page {
    let world = timeline::World {
        shelf: Arc::new(Mutex::new(Some(f.clone()))),
        cards: Box::new(Card::default),
        speakers: Arc::new(|| None),
        clip: Box::new(|_, _, _| {}),
        forget: Box::new(|_| {}),
        show: Box::new(|_| {}),
        closed: Box::new(|| {}),
    };
    timeline::Page::new(world, f.clone())
}
fn lines(gfx: &Rc<Gfx>, to: &Path) -> Result<()> {
    use mantel_kit::window::Handle;
    let dir = std::env::temp_dir().join(format!("mantel-timeline-pics-{}", std::process::id()));
    // Today at 4:00 PM here, on a made-up day.
    let four = 1_773_000_000_000u64;
    let four = four - mantel_recording::span::local(four) % 86_400_000 + 16 * 3_600_000;
    let hour = 3_600_000;
    let wide = (1720, 720);
    let shot = |name: &str, p: &mut timeline::Page, t: &Tokens, size: (f32, f32), scale: f32, now: u64| -> Result<()> {
        let dark = t.ink(mantel_kit::Ink::Text).r > 0.5;
        let back = |p: &mut Painter| p.fill(rect(0.0, 0.0, size.0, size.1), 0.0, if dark { rgb(0x202024) } else { rgb(0xf4f4f6) });
        let words = WORDS.map(String::from);
        let mut st = State::default();
        let mut view = |ui: &mut mantel_kit::Ui<_>| {
            let a = title_area(ui, size, "Timeline", &words, false, true);
            p.view(ui, a);
            if !p.plays() && !p.idle() {
                ui.wake(0);
            }
        };
        let end = Instant::now() + Duration::from_secs(60);
        while offscreen::record(gfx, t, &mut st, now, &mut view)?.wake.is_some_and(|w| w == 0) && Instant::now() < end {
            wait(Duration::from_millis(20));
        }
        let (bgra, _) = offscreen::picture(gfx, t, &mut st, size, scale, now, &back, &mut view)?;
        keep(to, &format!("timeline-{name}"), &Picture { w: (size.0 * scale).ceil() as u32, h: (size.1 * scale).ceil() as u32, bgra })
    };
    let press = |p: &mut timeline::Page, keys: &[(Key, bool)]| {
        for (k, ctrl) in keys {
            p.key(*k, Mods { ctrl: *ctrl, ..NONE }, &mut State::default(), Handle::default());
        }
    };
    let (dark, light) = (tokens(true), tokens(false));
    let size = timeline::SIZE;

    let marks = [(0.12, Sort::Picture), (0.3, Sort::Marker), (0.304, Sort::Picture), (0.306, Sort::Marker), (0.55, Sort::Clip), (0.8, Sort::Marker), (0.93, Sort::Picture)];
    let f = footage(gfx, &dir.join("a"), &[(four, 2400, wide, 5.0), (four + hour, 900, wide, 5.0), (four + 2 * hour, 1500, (1280, 960), 5.0)], &marks)?;
    let now = four + 3 * hour;
    let mut p = timeline_of(&f);
    for (look, t) in [("dark", &dark), ("light", &light)] {
        for scale in [1.0, 1.5, 2.0] {
            shot(&format!("{look}-{:.0}", scale * 100.0), &mut p, t, size, scale, now)?;
        }
    }
    p.go(p.span.place(p.span.long * 3 / 10));
    shot("mark", &mut p, &dark, size, 1.0, now)?;
    press(&mut p, &[(Key::Char('i'), false)]);
    for (look, t) in [("dark", &dark), ("light", &light)] {
        shot(&format!("part-{look}"), &mut p, t, size, 1.0, now)?;
    }
    let contrast = dark.with_contrast(Contrast::sample());
    shot("part-contrast", &mut p, &contrast, size, 1.0, now)?;
    shot("part-large-text", &mut p, &dark.with_text_scale(2.25), size, 1.0, now)?;
    shot("part-small", &mut p, &dark, timeline::LEAST, 1.0, now)?;
    shot("part-small-large-text", &mut p, &light.with_text_scale(2.25), timeline::LEAST, 1.0, now)?;
    p.saving = timeline::Saving::Now;
    shot("saving", &mut p, &dark, size, 1.0, now)?;
    p.saving = timeline::Saving::Done(vec![1]);
    shot("saved", &mut p, &dark, size, 1.0, now)?;
    shot("saved-small", &mut p, &light, timeline::LEAST, 1.0, now)?;
    shot("saved-small-large-text", &mut p, &light.with_text_scale(2.25), timeline::LEAST, 1.0, now)?;
    p.saving = timeline::Saving::Failed("The clip could not be saved: There is not enough room on the disk.".into());
    shot("failed", &mut p, &dark, size, 1.0, now)?;
    p.saving = timeline::Saving::No;
    p.asking = true;
    shot("delete", &mut p, &dark, size, 1.0, now)?;
    shot("delete-small-large-text", &mut p, &dark.with_text_scale(2.25), timeline::LEAST, 1.0, now)?;
    p.asking = false;
    press(&mut p, &[(Key::Up, false); 8]);
    shot("zoomed", &mut p, &dark, size, 1.0, now)?;
    shot("zoomed-light", &mut p, &light, size, 1.5, now)?;
    press(&mut p, &[(Key::Up, false); 30]);
    shot("near", &mut p, &dark, size, 1.0, now)?;
    // What is old goes, and takes the beginning of the part along.
    press(&mut p, &[(Key::Char('0'), false)]);
    let from = p.part.map_or(0, |p| p.0);
    let mut list = f.list();
    list.sessions[0].start += (from + 20 * RATE - list.sessions[0].from) * 1000 / RATE;
    list.sessions[0].from = from + 20 * RATE;
    list.marks.retain(|m| m.at > from + 20 * RATE);
    p.sync(list);
    shot("eaten", &mut p, &dark, size, 1.0, now)?;
    let mut p = timeline_of(&f);
    shot("newest", &mut p, &dark, size, 1.0, now)?;
    press(&mut p, &[(Key::Up, false); 9]);
    shot("newest-zoomed", &mut p, &dark, size, 1.0, now)?;
    p.go(p.span.place(p.span.long / 2));
    press(&mut p, &[(Key::Char('0'), false), (Key::Space, false)]);
    shot("playing-begins", &mut p, &dark, size, 1.0, now)?;
    let begun = p.at;
    let mut stage = Stage::new(gfx)?;
    stage.resize(size, 1.5, 8.0)?;
    let (mut st, words) = (State::default(), WORDS.map(String::from));
    let (from, mut n, mut busy) = (Instant::now(), 0, Duration::ZERO);
    while from.elapsed() < Duration::from_secs(4) {
        let t = Instant::now();
        stage.paint(&dark, false, &mut st, now, &mut |ui| {
            let a = title_area(ui, size, "Timeline", &words, false, true);
            p.view(ui, a);
        })?;
        (n, busy) = (n + 1, busy + t.elapsed());
        wait(Duration::from_millis(12));
    }
    println!("the window is drawn in {:.1} ms while it plays", busy.as_secs_f64() * 1000.0 / n as f64);
    wait(Duration::from_millis(3000));
    shot("playing", &mut p, &dark, size, 1.0, now)?;
    println!("after seven seconds of playing it is {:.2} seconds further", (p.at - begun) as f64 / RATE as f64);
    p.closed();

    let evening = four + 5 * hour;
    let runs: Vec<Run> = (0..70).map(|i| (evening + i * 13 * 60_000, 2 + (i % 5) as i64 * 2, (640, 360), 1.0)).collect();
    let f = footage(gfx, &dir.join("b"), &runs, &[(0.5, Sort::Marker)])?;
    shot("many-gaps", &mut timeline_of(&f), &dark, size, 1.0, four + 24 * hour)?;
    let f = footage(gfx, &dir.join("c"), &[(evening, 2 * 3600, (860, 360), 20.0), (evening + 11 * hour, 6 * 3600, (860, 360), 20.0)], &[(0.2, Sort::Marker), (0.7, Sort::Picture)])?;
    let mut p = timeline_of(&f);
    shot("hours", &mut p, &dark, size, 1.0, four + 24 * hour)?;
    shot("hours-light-large-text", &mut p, &light.with_text_scale(2.25), size, 1.0, four + 24 * hour)?;
    f.clear().expect("it can be deleted");
    shot("empty", &mut p, &dark, size, 1.0, now)?;
    shot("empty-light", &mut p, &light, timeline::LEAST, 1.0, now)?;
    p.closed();
    drop((p, f));
    // Whoever still read something is done in a moment.
    for _ in 0..20 {
        wait(Duration::from_millis(100));
        if std::fs::remove_dir_all(&dir).is_ok() {
            break;
        }
    }
    Ok(())
}
