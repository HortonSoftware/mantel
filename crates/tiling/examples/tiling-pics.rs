//! `cargo run -p mantel-tiling --example tiling-pics -- <folder>`: every layout as a picture, and what the bar shows as `items-tiling.json`,
//! which `mantel --render module out.png items=<file>` draws. It opens no window and moves none.
use mantel_protocol::json;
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
    let mut b = b"BM".to_vec();
    b.extend([54 + px.len() as u32, 0, 54, 40, wide as u32, (-high) as u32, 1 | 32 << 16, 0, 0, 0, 0, 0, 0].iter().flat_map(|v| v.to_le_bytes()));
    b.extend(px);
    std::fs::write(to.join("tiling-layouts.bmp"), b).expect("it can be written");

    let mut e = Engine::default();
    let put = |name: &str, e: &Engine, w: Option<Shown>| {
        let v = json!({ "id": "tiling", "name": "Window arranging", "items": items(e, w.as_ref()) });
        std::fs::write(to.join(format!("items-{name}.json")), v.to_string()).expect("it can be written");
    };
    e.see(1, View { screens: Dry.screens(), ..View::default() });
    put("tiling-off", &e, None);
    e.set_on("made-up-1", true);
    e.set_on("made-up-2", true);
    e.set_layout("made-up-2", LAYOUTS[2].0);
    put("tiling", &e, Some(Shown { program: "Notepad".into(), floats: false, always: false }));
}
