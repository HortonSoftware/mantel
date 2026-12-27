//! Every state as a PNG file, from a made-up desktop: `cargo run -p mantel-recording --example recording-pics -- <folder>`. It opens no window,
//! records nothing real and makes no sound. What the bar shows is written as `items-*.json`, and drawn by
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
use mantel_kit::{offscreen, system, Key, Mods, State, Tokens};
use mantel_protocol::json;
use mantel_recording::gpu::{rect as at, Draw, Gpu};
use mantel_recording::live::{add, lock, Back, Background, Face, Going, Settings};
use mantel_recording::module::items;
use mantel_recording::mp4::*;
use mantel_recording::sound::Which;
use mantel_recording::store::Store;
use mantel_recording::tape::{create, Hear as Sounds};
use mantel_recording::trimmer::{Page, Saving};
use mantel_recording::video::*;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Mutex;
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
        let v = json!({ "id": "recording", "name": "Recording", "items": items(&f, store) });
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
