//! `cargo run -p mantel-tiling --example tiling-pics -- <folder>`: every layout as a picture, and what the bar shows as `items-tiling.json`,
//! which `mantel --render module out.png items=<file>` draws. The preview of a drag is `tiling-preview-above-dark.bmp` and so on. It
//! opens no window and moves none.
use mantel_kit::compose::Gfx;
use mantel_kit::shapes;
use mantel_kit::shapes::color::rgb;
use mantel_kit::system::prepare_thread;
use mantel_kit::Tokens;
use mantel_protocol::json;
use mantel_tiling::bubble::Skin;
use mantel_tiling::engine::{Before, Engine, Hand, Seen, Shape, Step, View};
use mantel_tiling::geom::{rect, Rect};
use mantel_tiling::kind::Kind;
use mantel_tiling::layout::{Room, Sizes, LAYOUTS};
use mantel_tiling::module::{items, Shown};
use mantel_tiling::world::{Dry, World};
use std::path::PathBuf;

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

/// Three windows that are arranged, and one in hand at some side of the one in the middle, or at the far edge of the screen. At half its
/// size, as on a screen at 100%. The engine itself says where the place is.
fn preview(gfx: &Gfx, dark: bool, contrast: bool, at: At) -> Vec<u8> {
    let (places, place, hand) = held(at);
    let accent = rgb(0x4c8dff);
    let t = Tokens::new(dark, accent);
    let t = if contrast { t.with_contrast(mantel_kit::Contrast::sample()) } else { t };
    let skin = Skin::new(&t, true);
    let r = |r: Rect| shapes::rect(r.x as f32, r.y as f32, r.w as f32, r.h as f32);
    let (page, bar, ink) = if dark { (rgb(0x23262b), rgb(0x30343b), rgb(0x565c66)) } else { (rgb(0xfafafa), rgb(0xe9ebef), rgb(0xc2c7cf)) };
    gfx.offscreen(1720, 720, 0.5, |p| {
        p.fill_gradient(shapes::rect(0.0, 0.0, 3440.0, 1440.0), 0.0, &[(0.0, rgb(0x3b5f8a)), (1.0, rgb(0x8a5f7d))], false);
        let win = |w: Rect| {
            let w = r(w);
            p.fill(w, 10.0, page);
            p.fill(shapes::rect(w.x, w.y, w.w, 44.0), 10.0, bar);
            for i in 0..((w.h as usize - 130) / 52).min(14) {
                p.fill(shapes::rect(w.x + 40.0, w.y + 90.0 + i as f32 * 52.0, (w.w - 80.0) * [0.9, 0.7, 0.8, 0.45][i % 4], 14.0), 7.0, ink);
            }
        };
        places.into_iter().for_each(win);
        skin.draw(p, r(place));
        win(hand);
    })
    .expect("it can be painted")
}

type At = fn(Rect) -> (i32, i32);
/// The windows that are there, the place that is shown, and the window in hand.
fn held(at: At) -> (Vec<Rect>, Rect, Rect) {
    let mut v = View { screens: Dry.screens(), ..View::default() };
    let own = rect(1300, 400, 1000, 640);
    let one = |id: isize| {
        let place = rect(100 + 800 * id as i32, 200, 700, 500);
        Seen { id, pid: 7, kind: Kind::Tile, shape: Shape::Normal, here: true, screen: 0, place, snapped: false, least: (300, 200), busy: false, before: Before { outer: place, large: false } }
    };
    v.seen = (0..3).map(|i| one(i + 1)).collect();
    let mut e = Engine::default();
    e.see(1, v.clone());
    e.set_on("made-up-1", true);
    e.steps().into_iter().for_each(|s| {
        if let Step::Place(id, r) = s {
            v.seen.iter_mut().filter(|w| w.id == id).for_each(|w| w.place = r);
        }
    });
    v.seen.insert(0, Seen { place: own, ..one(9) });
    e.see(1000, v.clone());
    e.grab(9, own);
    let p = at(v.seen[2].place);
    let hand = rect(p.0 - 420, p.1 - 24, own.w, own.h);
    let place = e.preview(&Hand { place: hand, large: false, pointer: p, shift: false }).expect("it has a place there");
    (v.seen[1..].iter().map(|s| s.place).collect(), place, hand)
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
            let room = Room { layout: l.0, sizes: &none, work: rect(0, 48, w * k, h * k - 48), gap: 8, scale: 1.0, made: None };
            for (i, r) in room.arrange(&vec![(0, 0); *n]).places.into_iter().flatten().enumerate() {
                window(&mut px, wide, rect(x + r.x / k, y + r.y / k, r.w / k, r.h / k), colors[i]);
            }
        }
    }
    save(to.join("tiling-layouts.bmp"), &px, wide, high);

    let _drawing = prepare_thread().expect("it can draw");
    let gfx = Gfx::new().expect("it can draw");
    let sides: [(&str, At); 4] = [("above", |r| (r.centre().0, r.y + 40)), ("below", |r| (r.centre().0, r.bottom() - r.h / 4)), ("beside", |r| (r.x + 60, r.centre().1)), ("edge", |_| (3425, 700))];
    for (name, dark, contrast) in [("dark", true, false), ("light", false, false), ("contrast", true, true)] {
        for (side, at) in sides {
            save(to.join(format!("tiling-preview-{side}-{name}.bmp")), &preview(&gfx, dark, contrast, at), 1720, 720);
        }
    }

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
