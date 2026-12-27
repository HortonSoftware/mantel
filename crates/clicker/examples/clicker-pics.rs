//! Every state as a PNG file: `cargo run -p mantel-clicker --example clicker-pics -- <folder>`. It opens no window and clicks nowhere.
//! What the bar shows is written as `items-*.json`, and drawn by `mantel --render module out.png items=<file>`, or `module-grown`,
//! `modules` and `modules-low` in place of `module`.
use mantel_capture::freeze::Grab;
use mantel_capture::front::Front;
use mantel_capture::geom::{area, Screen};
use mantel_capture::overlay::measure;
use mantel_capture::png;
use mantel_capture::session::Session;
use mantel_capture::shots::{Picture, Shot, Shots};
use mantel_capture::store::now;
use mantel_clicker::body::Dry;
use mantel_clicker::brake::Why;
use mantel_clicker::clicker::{Face, Phase};
use mantel_clicker::model::Model;
use mantel_clicker::module::items;
use mantel_clicker::page::{Do, Page, SIZE};
use mantel_clicker::plan::*;
use mantel_clicker::store::Store;
use mantel_kit::compose::{Align, Gfx, Painter, TextStyle};
use mantel_kit::shapes::color::{rgb, Color};
use mantel_kit::shapes::rect;
use mantel_kit::window::title_area;
use mantel_kit::{offscreen, system, Mods, State, Tokens, Ui};
use mantel_protocol::json;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Graphics::Capture::GraphicsCaptureItem;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, PeekMessageW, MSG, PM_REMOVE};
use windows::UI::Composition::ContainerVisual;

fn main() -> Result<()> {
    let to = std::env::args().nth(1).map_or_else(|| PathBuf::from("target/pics"), PathBuf::from);
    std::fs::create_dir_all(&to).expect("the folder can be made");
    let _drawing = system::prepare_thread()?;
    let gfx = Gfx::new()?;
    let dir = std::env::temp_dir().join(format!("mantel-clicker-pics-{}", std::process::id()));
    for (look, dark) in [("dark", true), ("light", false)] {
        for (scale, text) in [(1.0, 1.0), (1.5, 1.0), (1.0, 2.0)] {
            let _ = std::fs::remove_dir_all(&dir);
            let name = format!("{look}-{:.0}{}", scale * 100.0, if text > 1.0 { "-large-text" } else { "" });
            window(&gfx, &to, &name, &dir, Tokens::new(dark, accent(dark)).with_text_scale(text), scale)?;
        }
        places(&gfx, &to, look, dark)?;
    }
    let _ = std::fs::remove_dir_all(&dir);
    bar(&to, &dir);
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
fn accent(dark: bool) -> Color {
    rgb(if dark { 0x8b7cff } else { 0x2f6fe0 })
}
fn keep(to: &Path, name: &str, p: &Picture) -> Result<()> {
    std::fs::write(to.join(format!("{name}.png")), png::encode(p)?).expect("the picture can be written");
    println!("{name}");
    Ok(())
}

fn window(gfx: &Rc<Gfx>, to: &Path, name: &str, dir: &Path, t: Tokens, scale: f32) -> Result<()> {
    let model = Arc::new(Model::new(Store::open(dir).expect("a scratch folder"), Box::new(Dry)));
    model.seen(true);
    let mut page = Page::new(model.clone(), Box::new(|| {}), Box::new(|| {}));
    let words = ["Minimise", "Maximise", "Restore", "Close"].map(String::from);
    let k = 1.0 + (t.text_scale - 1.0) * 0.6;
    let save = |what: &str, page: &mut Page, high: f32, y: f32| -> Result<()> {
        let size = (SIZE.0 * k, high);
        let mut st = State::default();
        st.scroll_to("all", y);
        let back = |p: &mut Painter| p.fill(rect(0.0, 0.0, size.0, size.1), 0.0, if t.palette.dark { rgb(0x202024) } else { rgb(0xf4f4f6) });
        let view = &mut |ui: &mut Ui<Do>| {
            let a = title_area(ui, size, "Auto clicker", &words, false, true);
            page.draw(ui, a);
        };
        let (bgra, _) = offscreen::picture(gfx, &t, &mut st, size, scale, now(), &back, view)?;
        keep(to, &format!("{what}-{name}"), &Picture { w: (size.0 * scale).ceil() as u32, h: (size.1 * scale).ceil() as u32, bgra })
    };
    save("window", &mut page, SIZE.1, 0.0)?;
    model
        .change(|p| {
            *p = Plan {
                rate: 2.5,
                per: Per::Minute,
                button: Button::Right,
                kind: Kind::Hold,
                end: End::Seconds(300),
                at: At::Places,
                places: vec![(300, 200), (640, 420), (900, 260)],
                spread: 20,
                mouse_stops: false,
            }
        })
        .expect("a scratch folder");
    page.done(Do::Delete(2), None);
    save("window-all", &mut page, 1050.0 * k, 0.0)?;
    save("window-end", &mut page, SIZE.1, 1e4)?;
    page.trouble = Some("Place 2 is on no screen any more.".into());
    save("window-trouble", &mut page, SIZE.1, 0.0)?;
    page.trouble = None;
    model.start().expect("nothing is against it");
    save("window-counting", &mut page, SIZE.1, 0.0)?;
    model.end();
    let _ = model.start();
    let model = Arc::new(Model::new(Store::open(dir).expect("a scratch folder"), Box::new(Dry)));
    model.seen(true);
    model.pressed().expect("nothing is against it");
    while !matches!(model.face().phase, Phase::Running { .. }) {
        std::thread::sleep(Duration::from_millis(5));
    }
    save("window-running", &mut Page::new(model.clone(), Box::new(|| {}), Box::new(|| {})), SIZE.1, 0.0)?;
    model.end();
    Ok(())
}

fn wait(t: Duration) {
    let end = Instant::now() + t;
    while Instant::now() < end {
        // SAFETY: the message lives through both calls.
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
/// A made-up desktop with a game that wants clicks.
fn places(gfx: &Rc<Gfx>, to: &Path, look: &str, dark: bool) -> Result<()> {
    let (w, h) = (1280.0, 800.0);
    let bgra = gfx.offscreen(w as u32, h as u32, 1.0, |p| {
        p.fill_gradient(rect(0.0, 0.0, w, h), 0.0, &if dark { [(0.0, rgb(0x15203f)), (1.0, rgb(0x4b2f6b))] } else { [(0.0, rgb(0x9cc9f0)), (1.0, rgb(0xf6d3b8))] }, false);
        let r = rect(w * 0.15, h * 0.12, w * 0.7, h * 0.6);
        p.fill(r, 10.0, if dark { rgb(0x1e2029) } else { rgb(0xfcfcfe) });
        for (i, s) in ["Cast off", "Row", "Raise the sail"].iter().enumerate() {
            let b = rect(r.x + 60.0 + i as f32 * 270.0, r.y + 190.0, 220.0, 90.0);
            p.fill(b, 14.0, rgb([0x2f8dff, 0x2fbf71, 0xf08c4a][i]));
            p.text(s, b, TextStyle { size: 20.0, weight: 600, align: Align::Center, color: Color::WHITE, wrap: false });
        }
    })?;
    let shots = Shots::new(vec![Shot { screen: Screen { area: area(0, 0, w as i32, h as i32), scale: 1.0 }, bgra }]);
    let s = Session::places(shots, measure(gfx), (900, 500), &[(330, 330), (600, 330)]);
    let mut f = Front::new(gfx, s, Tokens::new(dark, accent(dark)), true)?;
    let none = Mods::default();
    f.moved(880, 340, none);
    f.down(880, 340, none);
    f.up(880, 340, none);
    f.moved(900, 520, none);
    f.refresh()?;
    wait(Duration::from_millis(900));
    keep(to, &format!("places-{look}"), &seen(&f.scenes[0].root)?)
}

fn bar(to: &Path, dir: &Path) {
    let s = Store::open(dir).expect("a scratch folder");
    let plan = Plan { end: End::Clicks(5000), at: At::Places, places: vec![(1, 1); 3], ..Plan::default() };
    let since = now() - 83_000;
    let states = [
        ("ready", Face::default()),
        ("stopped", Face { phase: Phase::Still, why: Some(Why::Corner) }),
        ("counting", Face { phase: Phase::Counting(now() + 60_000), why: None }),
        ("clicking", Face { phase: Phase::Running { since, until: None }, why: None }),
        ("until", Face { phase: Phase::Running { since, until: Some(now() + 417_000) }, why: None }),
    ];
    for (name, f) in states {
        let plan = if name == "until" { &plan } else { s.now() };
        let v = json!({ "id": "clicker", "name": "Auto clicker", "items": items(&f, "Esc", plan, &s.presets(), s.current()) });
        std::fs::write(to.join(format!("items-{name}.json")), v.to_string()).expect("it can be written");
    }
}
