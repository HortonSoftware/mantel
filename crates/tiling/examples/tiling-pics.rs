//! `cargo run -p mantel-tiling --example tiling-pics -- <folder>`: every layout as a picture, and what the bar shows as `items-tiling.json`,
//! which `mantel --render module out.png items=<file>` draws. The preview of a drag is `tiling-preview-dark.bmp` and `-light`. It opens no
//! window and moves none.
use mantel_kit::compose::Gfx;
use mantel_kit::shapes;
use mantel_kit::shapes::color::rgb;
use mantel_kit::system::prepare_thread;
use mantel_kit::Tokens;
use mantel_protocol::json;
use mantel_tiling::bubble::Skin;
use mantel_tiling::engine::{Engine, View};
use mantel_tiling::geom::{rect, Rect};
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

/// Three windows that are arranged, and one in hand that would go between two of them. At half its size, as on a screen at 100%.
fn preview(gfx: &Gfx, dark: bool, contrast: bool) -> Vec<u8> {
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
        let none = Sizes::new();
        let room = Room { layout: LAYOUTS[0].0, sizes: &none, work: rect(0, 48, 3440, 1392), gap: 8, scale: 1.0 };
        room.arrange(&[(0, 0); 3]).places.into_iter().flatten().for_each(win);
        skin.draw(p, r(room.arrange(&[(0, 0); 4]).places[1].expect("it has room")));
        win(rect(1180, 620, 1000, 640));
    })
    .expect("it can be painted")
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
            let room = Room { layout: l.0, sizes: &none, work: rect(0, 48, w * k, h * k - 48), gap: 8, scale: 1.0 };
            for (i, r) in room.arrange(&vec![(0, 0); *n]).places.into_iter().flatten().enumerate() {
                window(&mut px, wide, rect(x + r.x / k, y + r.y / k, r.w / k, r.h / k), colors[i]);
            }
        }
    }
    save(to.join("tiling-layouts.bmp"), &px, wide, high);

    let _drawing = prepare_thread().expect("it can draw");
    let gfx = Gfx::new().expect("it can draw");
    for (name, dark, contrast) in [("dark", true, false), ("light", false, false), ("contrast", true, true)] {
        save(to.join(format!("tiling-preview-{name}.bmp")), &preview(&gfx, dark, contrast), 1720, 720);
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
