//! Every state of a capture as a PNG file, from a made-up desktop: `cargo run -p mantel-capture --example pics -- <folder>`. It
//! opens no window. The compositor itself draws the screens, and a visual can be captured like a window can.
//! With `--measure` it takes the time until the first frame instead.
use mantel_capture::freeze::Grab;
use mantel_capture::front::Front;
use mantel_capture::geom::*;
use mantel_capture::overlay::session;
use mantel_capture::png;
use mantel_capture::shots::{Picture, Shot, Shots};
use mantel_kit::compose::{Align, Bitmap, Gfx, Painter, TextStyle};
use mantel_kit::shapes::color::{rgb, Color};
use mantel_kit::shapes::rect;
use mantel_kit::{system, Key, Mods, Tokens};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Graphics::Capture::GraphicsCaptureItem;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, PeekMessageW, MSG, PM_REMOVE};
use windows::UI::Composition::ContainerVisual;

const NONE: Mods = Mods { shift: false, ctrl: false, alt: false, repeat: false };

fn main() -> Result<()> {
    let arg = std::env::args().nth(1);
    let _drawing = system::prepare_thread()?;
    if arg.as_deref() == Some("--measure") {
        return [(2560, 1440, 1.25), (3840, 2160, 1.5)].into_iter().try_for_each(|(w, h, s)| measure(w, h, s));
    }
    let only = arg.as_deref() == Some("--easel");
    let to = arg.filter(|_| !only).map_or_else(|| PathBuf::from("target/pics"), PathBuf::from);
    std::fs::create_dir_all(&to).expect("the folder can be made");
    let gfx = Gfx::new()?;
    if only {
        return easel(&gfx, &to);
    }
    for (look, dark) in [("dark", true), ("light", false)] {
        for scale in [1.0, 1.5] {
            all(&gfx, &to, &format!("{look}-{:.0}", scale * 100.0), dark, scale)?;
        }
    }
    each_tool(&gfx, &to)?;
    two(&gfx, &to)?;
    easel(&gfx, &to)
}

fn tokens(dark: bool) -> Tokens {
    Tokens::new(dark, if dark { rgb(0x8b7cff) } else { rgb(0x2f6fe0) })
}
fn wait(t: Duration) {
    let end = Instant::now() + t;
    while Instant::now() < end {
        pump();
        std::thread::sleep(Duration::from_millis(4));
    }
}
fn pump() {
    unsafe {
        let mut m = MSG::default();
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&m);
        }
    }
}
/// What the compositor makes of a tree.
fn seen(root: &ContainerVisual) -> Result<Picture> {
    let item = GraphicsCaptureItem::CreateFromVisual(root)?;
    let b = Grab::new(D3D_DRIVER_TYPE_WARP)?;
    let g = b.begin(&item, None)?;
    // The first frames can come before the tree has all of its surfaces.
    wait(Duration::from_millis(60));
    let (w, h, bgra) = b.finish(g)?;
    Ok(Picture { w, h, bgra })
}
fn keep(to: &Path, name: &str, p: &Picture) -> Result<()> {
    std::fs::write(to.join(format!("{name}.png")), png::encode(p)?).expect("the picture can be written");
    println!("{name}");
    Ok(())
}
/// After all has come to rest, and while the caret is there.
fn save(f: &mut Front, to: &Path, name: &str) -> Result<()> {
    f.refresh()?;
    wait(Duration::from_millis(900));
    keep(to, name, &seen(&f.scenes[0].root)?)
}

/// The windows of a made-up desktop, in units of the screen, the front one first.
fn windows(w: f32, h: f32) -> Vec<(&'static str, mantel_kit::shapes::Rect)> {
    vec![("Notes", rect(w * 0.52, h * 0.16, w * 0.36, h * 0.52)), ("Report", rect(w * 0.10, h * 0.10, w * 0.52, h * 0.66)), ("Player", rect(w * 0.30, h * 0.60, w * 0.30, h * 0.26))]
}
fn paint_desktop(p: &mut Painter, w: f32, h: f32, dark: bool) {
    let back = if dark { [0x15203f, 0x4b2f6b, 0xc0607a] } else { [0x9cc9f0, 0xd8dcf5, 0xf6d3b8] };
    p.fill_gradient(rect(0.0, 0.0, w, h), 0.0, &[(0.0, rgb(back[0])), (0.55, rgb(back[1])), (1.0, rgb(back[2]))], false);
    p.circle(w * 0.78, h * 0.80, h * 0.34, rgb(back[2]).alpha(0.35));
    p.circle(w * 0.06, h * 0.86, h * 0.22, rgb(back[0]).alpha(0.4));
    let (paper, ink, bar) = if dark { (rgb(0x1e2029), rgb(0xe6e7ee), rgb(0x282b37)) } else { (rgb(0xfcfcfe), rgb(0x20232c), rgb(0xeceef4)) };
    let words = [
        "The harbour was quiet at noon.",
        "Three boats came in before the rain,",
        "and the fourth was seen at 4:00 PM.",
        "Account 5550 0100 is only an example.",
        "Bring the blue rope and two lamps.",
        "Nothing else was written down.",
    ];
    let text = |p: &Painter, s: &str, x: f32, y: f32, size: f32, weight: u16, c: Color| p.text(s, rect(x, y, 800.0, size * 1.5), TextStyle { size, weight, align: Align::Left, color: c, wrap: false });
    for (i, (name, r)) in windows(w, h).into_iter().enumerate().rev() {
        p.fill(r.inset(-9.0, -9.0).offset(0.0, 5.0), 16.0, Color::BLACK.alpha(0.14));
        p.fill(r, 8.0, paper);
        p.fill(rect(r.x, r.y, r.w, 34.0), 8.0, bar);
        text(p, name, r.x + 14.0, r.y + 7.0, 13.0, 600, ink);
        p.clip(r);
        match i {
            2 => {
                p.fill_gradient(rect(r.x, r.y + 34.0, r.w, r.h - 34.0), 0.0, &[(0.0, rgb(0x0d3b3f)), (1.0, rgb(0x2aa198))], true);
                p.circle(r.cx(), r.cy() + 16.0, 26.0, Color::WHITE.alpha(0.9));
            }
            _ => {
                text(p, if i == 0 { "Tuesday" } else { "A day by the water" }, r.x + 26.0, r.y + 52.0, 24.0, 700, ink);
                for n in 0..14 {
                    text(p, words[(n + i) % words.len()], r.x + 26.0, r.y + 98.0 + n as f32 * 25.0, 14.0, 400, ink.alpha(0.86));
                }
                if i == 1 {
                    let chart = rect(r.x + 330.0, r.y + 100.0, 150.0, 120.0);
                    [0.4, 0.7, 0.55, 0.95, 0.8].iter().enumerate().for_each(|(k, v)| p.fill(rect(chart.x + k as f32 * 30.0, chart.bottom() - 120.0 * v, 20.0, 120.0 * v), 4.0, rgb(0xf08c4a)));
                }
            }
        }
        p.unclip();
    }
    let b = rect(w * 0.5 - 260.0, h - 58.0, 520.0, 46.0);
    p.fill(b, 23.0, if dark { rgb(0x20222d) } else { rgb(0xf4f5fa) }.alpha(0.92));
    (0..8).for_each(|i| p.fill(rect(b.x + 18.0 + i as f32 * 38.0, b.y + 10.0, 26.0, 26.0), 7.0, rgb([0x4c7dff, 0xf5a524, 0x2fbf71, 0xe5484d, 0x8b7cff, 0x12a5b8, 0xf08c4a, 0x9aa0ad][i])));
    text(p, "4:00 PM", b.right() - 74.0, b.y + 13.0, 13.0, 600, ink);
}
/// A frozen screen, and the windows on it.
fn screen(gfx: &Gfx, a: Area, scale: f32, dark: bool) -> Result<(Shot, Vec<Area>)> {
    let (w, h) = (a.w as f32 / scale, a.h as f32 / scale);
    let bgra = gfx.offscreen(a.w as u32, a.h as u32, scale, |p| paint_desktop(p, w, h, dark))?;
    let all = windows(w, h).into_iter().map(|(_, r)| Area::touched(r.scale(scale)).offset(a.x, a.y)).collect();
    Ok((Shot { screen: Screen { area: a, scale }, bgra }, all))
}
fn front(gfx: &Rc<Gfx>, shots: Vec<Shot>, windows: Vec<Area>, at: (i32, i32), dark: bool) -> Result<Front> {
    Front::new(gfx, session(gfx, Shots::new(shots), windows, at), tokens(dark), true)
}

/// Moves and clicks as a hand would, in units of the first screen.
struct Hand<'a>(&'a mut Front, f32);
impl Hand<'_> {
    fn at(&self, p: (f32, f32)) -> (i32, i32) {
        ((p.0 * self.1).round() as i32, (p.1 * self.1).round() as i32)
    }
    fn go(&mut self, p: (f32, f32)) -> Result<()> {
        let (x, y) = self.at(p);
        self.0.moved(x, y, NONE);
        self.0.refresh()
    }
    fn down(&mut self, p: (f32, f32)) -> Result<()> {
        self.go(p)?;
        let (x, y) = self.at(p);
        self.0.down(x, y, NONE);
        self.0.refresh()
    }
    fn draw(&mut self, v: &[(f32, f32)]) -> Result<()> {
        self.down(v[0])?;
        v.iter().try_for_each(|p| self.go(*p))?;
        let (x, y) = self.at(v[v.len() - 1]);
        self.0.up(x, y, NONE);
        self.0.refresh()
    }
    fn press(&mut self, button: &str) -> Result<()> {
        let (x, y) = self.0.button(button).unwrap_or_else(|| panic!("no button {button}"));
        self.0.moved(x, y, NONE);
        self.0.down(x, y, NONE);
        self.0.up(x, y, NONE);
        self.0.refresh()
    }
    fn write(&mut self, s: &str) -> Result<()> {
        s.chars().for_each(|c| drop(self.0.key(Key::Char(c), NONE)));
        self.0.refresh()
    }
}
fn wave(x: f32, y: f32, w: f32) -> Vec<(f32, f32)> {
    (0..=40).map(|i| (x + w * i as f32 / 40.0, y + (i as f32 * 0.42).sin() * 14.0)).collect()
}

fn all(gfx: &Rc<Gfx>, to: &Path, name: &str, dark: bool, scale: f32) -> Result<()> {
    let size = area(0, 0, (1280.0 * scale) as i32, (800.0 * scale) as i32);
    let new = || -> Result<Front> {
        let (shot, windows) = screen(gfx, size, scale, dark)?;
        front(gfx, vec![shot], windows, ((420.0 * scale) as i32, (300.0 * scale) as i32), dark)
    };
    let file = |what: &str| format!("{what}-{name}");
    // Choosing.
    let mut f = new()?;
    Hand(&mut f, scale).go((486.0, 219.0))?;
    save(&mut f, to, &file("choose-area"))?;
    f.session.pick(mantel_capture::session::Do::Mode, 1);
    Hand(&mut f, scale).go((760.0, 400.0))?;
    save(&mut f, to, &file("choose-window"))?;
    f.session.pick(mantel_capture::session::Do::Mode, 2);
    Hand(&mut f, scale).go((180.0, 700.0))?;
    save(&mut f, to, &file("choose-screen"))?;
    let mut f = new()?;
    let mut hand = Hand(&mut f, scale);
    hand.down((160.0, 150.0))?;
    hand.go((620.0, 470.0))?;
    save(&mut f, to, &file("choose-drag"))?;
    // Chosen.
    let mut f = new()?;
    Hand(&mut f, scale).draw(&[(160.0, 150.0), (900.0, 520.0)])?;
    save(&mut f, to, &file("chosen"))?;
    let mut hand = Hand(&mut f, scale);
    everything(&mut hand)?;
    save(&mut f, to, &file("drawn"))?;
    let (x, y) = f.button("save").expect("there is a button to save");
    f.moved(x, y, NONE);
    f.hurry();
    save(&mut f, to, &file("name-of-a-button"))?;
    f.back("The picture could not be saved: There is not enough space on the disk. (os error 112)".into())?;
    save(&mut f, to, &file("not-saved"))?;
    let s = &f.session;
    keep(to, &file("saved"), &s.shots.finish(gfx, s.lit().unwrap_or_default(), s.marks())?)
}
fn everything(h: &mut Hand) -> Result<()> {
    h.press("Hide")?;
    h.draw(&[(152.0 + 14.0, 272.0), (420.0, 316.0)])?;
    h.press("Highlighter")?;
    h.draw(&[(168.0, 210.0), (380.0, 210.0)])?;
    h.press("Box")?;
    h.draw(&[(446.0, 160.0), (636.0, 320.0)])?;
    h.press("Arrow")?;
    h.draw(&[(420.0, 440.0), (520.0, 330.0)])?;
    h.press("Ellipse")?;
    h.draw(&[(680.0, 170.0), (800.0, 220.0)])?;
    h.press("Line")?;
    h.draw(&[(690.0, 330.0), (880.0, 330.0)])?;
    h.press("Pen")?;
    h.draw(&wave(690.0, 420.0, 170.0))?;
    h.press("Number")?;
    h.draw(&[(446.0, 160.0), (446.0, 160.0)])?;
    h.draw(&[(680.0, 195.0), (680.0, 195.0)])?;
    h.press("Text")?;
    h.draw(&[(200.0, 440.0), (200.0, 440.0)])?;
    h.write("Look here")?;
    h.press("Select")
}

/// Each tool in use, with its options, before the button is let go where that shows something.
fn each_tool(gfx: &Rc<Gfx>, to: &Path) -> Result<()> {
    for (_, name, _, _) in mantel_capture::session::TOOLS {
        let (shot, windows) = screen(gfx, area(0, 0, 1280, 800), 1.0, true)?;
        let mut f = front(gfx, vec![shot], windows, (400, 300), true)?;
        let mut h = Hand(&mut f, 1.0);
        h.draw(&[(160.0, 150.0), (900.0, 520.0)])?;
        h.press(name)?;
        match name {
            "Select" => {
                h.press("Box")?;
                h.draw(&[(446.0, 160.0), (636.0, 320.0)])?;
                h.press("Select")?;
                h.draw(&[(446.0, 240.0), (446.0, 240.0)])?;
            }
            "Crop" => {
                h.down((430.0, 170.0))?;
                h.go((700.0, 400.0))?;
            }
            "Pen" | "Highlighter" => h.draw(&wave(300.0, 400.0, 300.0))?,
            "Text" => {
                h.draw(&[(300.0, 380.0), (300.0, 380.0)])?;
                h.write("Two lamps\nand a rope")?;
            }
            "Number" => [(300.0, 200.0), (420.0, 300.0), (540.0, 400.0)].iter().try_for_each(|p| h.draw(&[*p, *p]))?,
            "Hide" => {
                h.draw(&[(168.0, 255.0), (420.0, 300.0)])?;
                h.0.session.pick(mantel_capture::session::Do::Style, 1);
                h.draw(&[(168.0, 320.0), (420.0, 370.0)])?;
            }
            _ => h.draw(&[(300.0, 420.0), (560.0, 250.0)])?,
        }
        save(&mut f, to, &format!("tool-{}", name.to_lowercase()))?;
    }
    Ok(())
}

/// A screen at 150 percent to the left of one at 100, and an area over both.
fn two(gfx: &Rc<Gfx>, to: &Path) -> Result<()> {
    let (left, right) = (area(-1920, -120, 1920, 1200), area(0, 0, 1280, 800));
    let (a, mut windows) = screen(gfx, left, 1.5, true)?;
    let (b, more) = screen(gfx, right, 1.0, true)?;
    windows.extend(more);
    let mut f = front(gfx, vec![b, a], windows, (-400, 300), true)?;
    let both = |f: &mut Front, name: &str| -> Result<()> {
        f.refresh()?;
        wait(Duration::from_millis(500));
        let all = left.around(right);
        let parts: Vec<_> = f.scenes.iter().map(|s| Ok((s.screen.area, seen(&s.root)?))).collect::<Result<_>>()?;
        let bgra = gfx.offscreen(all.w as u32, all.h as u32, 1.0, |p| {
            for (a, pic) in &parts {
                p.image(&Bitmap::new(pic.w, pic.h, pic.bgra.clone()), a.offset(-all.x, -all.y).rect(), 0.0, 1.0);
            }
        })?;
        keep(to, name, &Picture { w: all.w as u32, h: all.h as u32, bgra })
    };
    f.moved(-400, 300, NONE);
    both(&mut f, "two-screens-choose")?;
    f.down(-700, 200, NONE);
    f.moved(300, 560, NONE);
    f.up(300, 560, NONE);
    both(&mut f, "two-screens-chosen")
}

/// A saved picture to draw on: one that fits, and one that is larger than the screen.
fn easel(gfx: &Rc<Gfx>, to: &Path) -> Result<()> {
    for (name, dark, scale, (w, h)) in [("dark-100", true, 1.0, (720, 420)), ("light-150", false, 1.5, (2600, 1900))] {
        let bgra = gfx.offscreen(w, h, 1.0, |p| paint_desktop(p, w as f32, h as f32, dark))?;
        let on = Screen { area: area(0, 0, (1280.0 * scale) as i32, (800.0 * scale) as i32), scale };
        let (mut f, view) = mantel_capture::easel::front(gfx, Picture { w, h, bgra }, on, (300, 300), tokens(dark), true)?;
        let a = f.session.lit().unwrap_or_default();
        let at = |x: f32, y: f32| (a.x as f32 + a.w as f32 * x, a.y as f32 + a.h as f32 * y);
        let mut hand = Hand(&mut f, 1.0);
        hand.press("Arrow")?;
        hand.draw(&[at(0.3, 0.8), at(0.5, 0.5)])?;
        f.refresh()?;
        wait(Duration::from_millis(900));
        // The compositor scales what is under the root, so it needs one around it to be seen like on the screen.
        let around = gfx.compositor.CreateContainerVisual()?;
        around.SetSize(windows_numerics::Vector2 { X: view.screen.area.w as f32, Y: view.screen.area.h as f32 })?;
        around.Children()?.InsertAtTop(&f.scenes[0].root)?;
        keep(to, &format!("easel-{name}"), &seen(&around)?)?;
    }
    Ok(())
}

/// Bytes that belong to this program alone, and what of it is in memory.
fn memory() -> (usize, usize) {
    let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
    unsafe {
        let _ = GetProcessMemoryInfo(GetCurrentProcess(), &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, size_of_val(&m) as u32);
    }
    (m.PrivateUsage >> 20, m.WorkingSetSize >> 20)
}
fn measure(w: i32, h: i32, scale: f32) -> Result<()> {
    for turn in 0..4 {
        let empty = memory();
        let gfx = Gfx::new()?;
        let (shot, windows) = screen(&gfx, area(0, 0, w, h), scale, true)?;
        drop(gfx);
        let grab = Grab::new(D3D_DRIVER_TYPE_WARP)?;
        let start = Instant::now();
        let gfx = Gfx::new()?;
        let device = start.elapsed();
        let mut f = front(&gfx, vec![shot], windows, (400, 300), true)?;
        f.refresh()?;
        let painted = start.elapsed();
        let g = grab.begin(&GraphicsCaptureItem::CreateFromVisual(&f.scenes[0].root)?, None)?;
        while !g.came() {
            pump();
            std::thread::sleep(Duration::from_micros(500));
        }
        let first = start.elapsed();
        let open = memory();
        let ms = |d: Duration| format!("{:.0} ms", d.as_secs_f32() * 1000.0);
        println!(
            "{w}x{h} #{turn}: devices {}, all painted {}, first frame of the compositor {}; private {} -> {} MB, working set {} -> {} MB",
            ms(device),
            ms(painted),
            ms(first),
            empty.0,
            open.0,
            empty.1,
            open.1
        );
        drop((g, f, gfx));
        pump();
    }
    Ok(())
}
