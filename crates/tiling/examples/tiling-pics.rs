//! `cargo run -p mantel-tiling --example tiling-pics -- <folder>`: every layout as a picture, and what the bar shows as `items-tiling.json`,
//! which `mantel --render module out.png items=<file>` draws. What is to be seen during a drag and when a window arrives is
//! `side-dark-wide-100.png` and so on, as the compositor has it. It opens no window and moves none.
use mantel_capture::freeze::Grab;
use mantel_capture::png;
use mantel_capture::shots::Picture;
use mantel_kit::compose::{Bitmap, Gfx, Painter};
use mantel_kit::shapes;
use mantel_kit::shapes::color::rgb;
use mantel_kit::system::prepare_thread;
use mantel_kit::{Contrast, Tokens};
use mantel_protocol::json;
use mantel_tiling::engine::{Engine, Id, View};
use mantel_tiling::geom::{rect, Rect};
use mantel_tiling::layout::{Layout, Room, Sizes, LAYOUTS};
use mantel_tiling::module::{items, Shown};
use mantel_tiling::scene::{Arrival, On, Out, Role, Spot};
use mantel_tiling::stage::{Pill, Skin, Stage, ICON, MARGIN};
use mantel_tiling::world::{Dry, World};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::{Interface, Result};
use windows::Graphics::Capture::GraphicsCaptureItem;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, PeekMessageW, MSG, PM_REMOVE};
use windows::UI::Composition::Visual;
use windows_numerics::{Vector2, Vector3};

/// Like a window: with round corners and a title.
fn window(px: &mut [u8], wide: i32, r: Rect, color: [u8; 3]) {
    for y in r.y..r.bottom() {
        for x in r.x..r.right() {
            let (dx, dy) = ((r.x + 8 - x).max(x - r.right() + 9).max(0), (r.y + 8 - y).max(y - r.bottom() + 9).max(0));
            if dx * dx + dy * dy <= 66 {
                let i = ((y * wide + x) * 4) as usize;
                px[i..i + 3].copy_from_slice(&if y < r.y + 32 { color.map(|c| c - 24) } else { color });
            }
        }
    }
}

fn save(to: PathBuf, px: &[u8], wide: i32, high: i32) {
    let mut b = b"BM".to_vec();
    b.extend([54 + px.len() as u32, 0, 54, 40, wide as u32, (-high) as u32, 1 | 32 << 16, 0, 0, 0, 0, 0, 0].iter().flat_map(|v| v.to_le_bytes()));
    b.extend(px);
    std::fs::write(to, b).expect("it can be written");
}

/// A screen as somebody might have it. The first two windows are the other way round, because not every program follows the setting.
struct Set {
    name: &'static str,
    wide: i32,
    high: i32,
    scale: f32,
}
const WIDE: Set = Set { name: "wide-100", wide: 3440, high: 1440, scale: 1.0 };
const WIDE_LARGE: Set = Set { name: "wide-150", wide: 3440, high: 1440, scale: 1.5 };
const HD: Set = Set { name: "hd-100", wide: 1920, high: 1080, scale: 1.0 };
const HD_LARGE: Set = Set { name: "hd-150", wide: 1920, high: 1080, scale: 1.5 };

impl Set {
    fn work(&self) -> Rect {
        let bar = (48.0 * self.scale) as i32;
        rect(0, bar, self.wide, self.high - bar)
    }
    fn px(&self, v: i32) -> i32 {
        (v as f32 * self.scale).round() as i32
    }
    /// "Main and stack" with these windows in this order.
    fn main(&self, ids: &[Id]) -> Vec<(Id, Rect)> {
        let room = Room { layout: Layout::Main, sizes: &Sizes::new(), work: self.work(), gap: self.px(8), scale: self.scale, comfort: (self.px(480), self.px(320)), made: None };
        ids.iter().copied().zip(room.arrange(&vec![(0, 0); ids.len()]).places.into_iter().flatten()).collect()
    }
    /// The place where one is let go of so that it floats.
    fn out(&self, hot: bool) -> Option<Out> {
        let (w, (x, _)) = (self.work(), self.work().centre());
        Some(Out { place: rect(x - self.px(110), w.bottom() - self.px(24 + 48), self.px(220), self.px(48)), hot })
    }
    fn hand(&self, p: (i32, i32), w: i32, h: i32) -> Rect {
        rect(p.0 - self.px(w) * 2 / 5, p.1 - self.px(16), self.px(w), self.px(h))
    }
}
fn spots(then: &[(Id, Rect)], now: &[(Id, Rect)], hand: Id) -> Vec<Spot> {
    let role = |s: &(Id, Rect)| {
        if s.0 == hand {
            Role::Hand
        } else if now.contains(s) {
            Role::Stays
        } else {
            Role::Moves
        }
    };
    then.iter().map(|s| Spot { id: s.0, place: s.1, role: role(s) }).collect()
}

/// What one picture shows.
struct Case {
    name: &'static str,
    /// Where the windows are now, the one in hand apart.
    now: Vec<(Id, Rect)>,
    hand: Option<(Id, Rect)>,
    on: Option<On>,
    /// With the time that has gone.
    arrival: Option<(Arrival, u64)>,
}
fn cases(s: &Set) -> Vec<Case> {
    let on = |spots: Vec<Spot>, hints: Vec<Rect>, out: Option<Out>| Some(On { work: s.work(), scale: s.scale, spots, hints, out });
    let but = |all: &[(Id, Rect)], id: Id| all.iter().copied().filter(|w| w.0 != id).collect::<Vec<_>>();
    let (three, four) = (s.main(&[1, 2, 3]), s.main(&[1, 2, 3, 4]));
    let case = |name, now, hand, on| Case { name, now, hand, on, arrival: None };
    // A floating one at the left side of the large window: all three make room.
    let p = (three[0].1.x + s.px(90), three[0].1.centre().1);
    let side = case("side", three.clone(), Some((5, s.hand(p, 640, 420))), on(spots(&s.main(&[5, 1, 2, 3]), &three, 5), vec![], None));
    // The large one over the middle of a small one.
    let p = four[2].1.centre();
    let swap = case("swap", but(&four, 1), Some((1, s.hand(p, 640, 420))), on(spots(&s.main(&[3, 2, 1, 4]), &four, 1), vec![], s.out(false)));
    // One of here comes from the other screen, and one of here goes there.
    let mut then = four.clone();
    then[2].0 = 5;
    let here = case("screens-here", four.clone(), Some((5, s.hand(p, 640, 420))), on(spots(&then, &four, 5), vec![], s.out(false)));
    let mut now = s.main(&[5, 6]);
    let mut then = now.clone();
    then[0].0 = 3;
    let then = spots(&then, &now, 5);
    now.remove(0);
    let there = case("screens-there", now, None, on(then, vec![], None));
    // A floating one over the middle of another: nothing would happen, but at its sides it would.
    let r = three[0].1;
    let (w, h, low) = ((r.w / 4).min(s.px(240)), (r.h / 4).min(s.px(120)), (r.h / 3).min(s.px(320)));
    let hints = vec![rect(r.x, r.y, w, r.h), rect(r.right() - w, r.y, w, r.h), rect(r.x + w, r.y, r.w - 2 * w, h), rect(r.x + w, r.bottom() - low, r.w - 2 * w, low)];
    let hints = case("hints", three.clone(), Some((5, s.hand((r.centre().0, r.y + r.h * 2 / 5), 520, 300))), on(vec![], hints, None));
    // The large one on its way, and where it is let go of.
    let cold = case("out-cold", but(&four, 1), Some((1, s.hand((four[1].1.x - s.px(200), s.work().centre().1), 640, 300))), on(vec![], vec![], s.out(false)));
    let out = s.out(true).expect("there is one");
    let mut then = spots(&s.main(&[2, 3, 4]), &four, 1);
    then.push(Spot { id: 1, place: rect(0, 0, s.px(900), s.px(600)).centred(&s.work()), role: Role::Hand });
    let hot = case("out-hot", but(&four, 1), Some((1, s.hand(out.place.centre(), 640, 420))), on(then, vec![], Some(out)));
    let arrival = Arrival { id: 4, from: rect(s.wide / 5, s.high / 4, s.px(900), s.px(560)), to: four[3].1, work: s.work(), scale: s.scale };
    let come = [("arrival-1", 40), ("arrival-2", 120), ("arrival-3", 340)].map(|(name, ms)| Case { arrival: Some((arrival, ms)), ..case(name, four.clone(), None, None) });
    [side, swap, here, there, hints, cold, hot].into_iter().chain(come).collect()
}

/// Made-up programs: a round corner, a colour and a sign.
const SIGNS: [(u32, u32, char); 6] = [
    (0x3b82f6, 0x1d4ed8, '\u{e774}'),
    (0xf59e0b, 0xd97706, '\u{e8b7}'),
    (0x10b981, 0x047857, '\u{e8bd}'),
    (0xef4444, 0xb91c1c, '\u{e8d6}'),
    (0xa855f7, 0x7e22ce, '\u{e70f}'),
    (0x64748b, 0x334155, '\u{e756}'),
];
fn sign(p: &Painter, id: Id, r: shapes::Rect) {
    let (a, b, c) = SIGNS[(id as usize - 1) % SIGNS.len()];
    p.fill_gradient(r, r.w * 0.22, &[(0.0, rgb(a)), (1.0, rgb(b))], false);
    p.icon(c, r, r.w * 0.56, rgb(0xffffff));
}
fn icon(gfx: &Gfx, id: Id, side: u32) -> Rc<Bitmap> {
    Bitmap::new(side, side, gfx.offscreen(side, side, 1.0, |p| sign(p, id, p.area())).expect("it can be painted"))
}
/// A program with a title, a list at its side, and lines of text.
fn page(p: &Painter, dark: bool, id: Id, w: Rect, k: f32) {
    let dark = dark != (id <= 2);
    let w = shapes::rect(w.x as f32, w.y as f32, w.w as f32, w.h as f32);
    let (page, bar, ink) = if dark { (rgb(0x1f2126), rgb(0x2a2d34), rgb(0x4a4f59)) } else { (rgb(0xfdfdfd), rgb(0xeceef2), rgb(0xc9cdd5)) };
    p.fill(w.inset(-k, -k), 9.0 * k, rgb(0).alpha(0.3));
    p.fill(w, 8.0 * k, page);
    p.fill(shapes::rect(w.x, w.y, w.w, 34.0 * k), 8.0 * k, bar);
    sign(p, id, shapes::rect(w.x + 10.0 * k, w.y + 9.0 * k, 16.0 * k, 16.0 * k));
    p.fill(shapes::rect(w.x + 36.0 * k, w.y + 13.0 * k, 120.0 * k, 8.0 * k), 4.0 * k, ink);
    let rows = ((w.h / k - 70.0) / 30.0) as usize;
    for i in 0..rows {
        let y = w.y + (56.0 + i as f32 * 30.0) * k;
        if i < 9 {
            p.fill(shapes::rect(w.x + 18.0 * k, y, 90.0 * k, 9.0 * k), 4.0 * k, ink.alpha(0.6));
        }
        p.fill(shapes::rect(w.x + 140.0 * k, y, (w.w - 170.0 * k) * [0.9, 0.7, 0.8, 0.45, 0.0][(i + id as usize) % 5], 9.0 * k), 4.0 * k, ink);
    }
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
        std::thread::sleep(Duration::from_millis(3));
    }
}
/// The desktop, what the module draws as the compositor has it, and the window in hand, one over the other as on a screen.
fn picture(gfx: &Rc<Gfx>, grab: &Grab, s: &Set, t: &Tokens, c: &Case) -> Result<Picture> {
    let (dark, k, size) = (t.palette.dark, s.scale, (s.wide as f32, s.high as f32));
    let root = gfx.compositor.CreateContainerVisual()?;
    root.SetSize(Vector2 { X: size.0, Y: size.1 })?;
    let desktop = gfx.layer()?;
    desktop.paint(size.0, size.1, 1.0, |p| {
        p.fill_gradient(p.area(), 0.0, &if dark { [(0.0, rgb(0x15203f)), (1.0, rgb(0x4b2f6b))] } else { [(0.0, rgb(0x9cc9f0)), (1.0, rgb(0xf6d3b8))] }, false);
        c.now.iter().for_each(|w| page(p, dark, w.0, w.1, k));
    })?;
    let skin = Skin::new(t, true);
    let mut stage = Stage::new(gfx, skin, s.work(), k)?;
    stage.root.SetOffset(Vector3 { X: s.work().x as f32, Y: s.work().y as f32, Z: 0.0 })?;
    let hand = gfx.layer()?;
    if let Some((id, r)) = c.hand {
        hand.paint(size.0, size.1, 1.0, |p| page(p, dark, id, r, k))?;
    }
    for v in [&desktop.visual.cast::<Visual>()?, &stage.root.cast()?, &hand.visual.cast()?] {
        root.Children()?.InsertAtTop(v)?;
    }
    // All of it is there before anything moves.
    wait(Duration::from_millis(60));
    let mut pill = None;
    if let Some(o) = &c.on {
        stage.set(Some(o), &|id| c.now.iter().find(|w| w.0 == id).map(|w| w.1))?;
        if let Some(o) = o.out {
            let m = (MARGIN * k).round();
            let mut one = Pill::new(gfx, &skin, (o.place.w as f32, o.place.h as f32), k)?;
            one.root.SetOffset(Vector3 { X: o.place.x as f32 - m, Y: o.place.y as f32 - m, Z: 0.0 })?;
            root.Children()?.InsertAtTop(&one.root)?;
            one.hot(o.hot)?;
            pill = Some(one);
        }
    }
    if let Some((a, _)) = &c.arrival {
        stage.arrive(a)?;
    }
    for id in stage.wants() {
        stage.icon(id, &icon(gfx, id, (ICON * k) as u32))?;
    }
    wait(Duration::from_millis(c.arrival.map_or(700, |a| a.1)));
    let begun = grab.begin(&GraphicsCaptureItem::CreateFromVisual(&root)?, None)?;
    // The first frame is the one that is kept. It only comes if this thread goes on.
    wait(Duration::from_millis(60));
    let (w, h, bgra) = grab.finish(begun)?;
    drop(pill);
    Ok(Picture { w, h, bgra })
}
fn previews(to: &Path) -> Result<()> {
    let _drawing = prepare_thread()?;
    let gfx = Gfx::new()?;
    let grab = Grab::new(D3D_DRIVER_TYPE_WARP)?;
    let accent = rgb(0x4c8dff);
    let (dark, light) = (Tokens::new(true, accent), Tokens::new(false, accent));
    let contrast = dark.with_contrast(Contrast::sample());
    for (look, t, s) in [("dark", dark, WIDE), ("light", light, WIDE), ("contrast", contrast, WIDE), ("light", light, HD), ("dark", dark, HD_LARGE), ("light", light, WIDE_LARGE)] {
        for c in cases(&s) {
            let p = picture(&gfx, &grab, &s, &t, &c)?;
            std::fs::write(to.join(format!("{}-{look}-{}.png", c.name, s.name)), png::encode(&p)?).expect("it can be written");
        }
    }
    Ok(())
}

fn main() {
    let to = std::env::args().nth(1).map_or_else(|| PathBuf::from("target/pics"), PathBuf::from);
    std::fs::create_dir_all(&to).expect("the folder can be made");
    // Each layout is a row with 1 to 6 windows, on a screen of 3440 x 1440 at a quarter of its size.
    let (w, h, k, counts) = (860, 360, 4, [2, 3, 4, 5, 6]);
    let (wide, high) = ((w + 20) * counts.len() as i32, (h + 20) * LAYOUTS.len() as i32);
    let mut px = vec![60u8; (wide * high * 4) as usize];
    let colors = [[0xd9, 0x9a, 0x6c], [0x8f, 0xb8, 0x6a], [0x7a, 0x8a, 0xe0], [0xc0, 0x86, 0xc9], [0x6a, 0xc0, 0xd8], [0xb0, 0xb0, 0xb0]];
    let none = Sizes::new();
    for (row, l) in LAYOUTS.iter().enumerate() {
        for (at, n) in counts.iter().enumerate() {
            let (x, y) = (at as i32 * (w + 20) + 10, row as i32 * (h + 20) + 10);
            window(&mut px, wide, rect(x, y, w, h), [0x40, 0x2a, 0x30]);
            let room = Room { layout: l.0, sizes: &none, work: rect(0, 48, w * k, h * k - 48), gap: 8, scale: 1.0, comfort: (0, 0), made: None };
            for (i, r) in room.arrange(&vec![(0, 0); *n]).places.into_iter().flatten().enumerate() {
                window(&mut px, wide, rect(x + r.x / k, y + r.y / k, r.w / k, r.h / k), colors[i]);
            }
        }
    }
    save(to.join("tiling-layouts.bmp"), &px, wide, high);

    previews(&to).expect("it can be drawn");

    let mut e = Engine::default();
    let put = |name: &str, e: &Engine, w: Option<Shown>, floating: &[Shown]| {
        let v = json!({ "id": "tiling", "name": "Window arranging", "items": items(e, w.as_ref(), floating) });
        std::fs::write(to.join(format!("items-{name}.json")), v.to_string()).expect("it can be written");
    };
    e.see(1, View { screens: Dry.screens(), ..View::default() });
    put("tiling-off", &e, None, &[]);
    e.set_on("made-up-1", true);
    e.set_on("made-up-2", true);
    e.set_layout("made-up-2", LAYOUTS[2].0);
    let one = |id, program: &str, title: Option<&str>, always| Shown { id, program: program.into(), title: title.map(String::from), floats: true, always };
    let notes = Shown { floats: false, ..one(1, "Notepad", None, false) };
    put("tiling", &e, Some(notes.clone()), &[]);
    let floating = [one(2, "File Explorer", Some("Pictures"), false), one(3, "File Explorer", Some("Invoices for the garden club, spring and summer"), false), one(4, "Calculator", None, true)];
    put("tiling-floating", &e, Some(notes), &floating);
}
