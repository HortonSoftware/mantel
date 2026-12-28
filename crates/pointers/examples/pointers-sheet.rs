//! All pointers in one picture for each size, in all colours, on light, dark and coloured ground, and some of them enlarged:
//! `cargo run -p mantel-pointers --example pointers-sheet -- <folder> [set]`. It opens no window and changes no pointer.
use mantel_capture::png;
use mantel_capture::shots::Picture;
use mantel_pointers::draw::{draw, Colours, Image};
use mantel_pointers::shapes::{Shape, Style, ALL, STYLES};
use std::path::{Path, PathBuf};

struct Sheet(Picture);
impl Sheet {
    fn new(w: u32, h: u32, ground: impl Fn(u32, u32) -> [u8; 3]) -> Sheet {
        let bgra = (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .flat_map(|(x, y)| {
                let [r, g, b] = ground(x, y);
                [b, g, r, 255]
            })
            .collect();
        Sheet(Picture { w, h, bgra })
    }
    fn put(&mut self, i: &Image, x: u32, y: u32, zoom: u32) {
        for (b, a) in (0..i.size * zoom).flat_map(|b| (0..i.size * zoom).map(move |a| (b, a))) {
            let (px, py) = (x + a, y + b);
            if px >= self.0.w || py >= self.0.h {
                continue;
            }
            let from = &i.bgra[((b / zoom * i.size + a / zoom) * 4) as usize..][..4];
            let to = &mut self.0.bgra[((py * self.0.w + px) * 4) as usize..][..4];
            let k = from[3] as u32;
            (0..3).for_each(|c| to[c] = ((from[c] as u32 * k + to[c] as u32 * (255 - k)) / 255) as u8);
        }
    }
    fn mark(&mut self, i: &Image, x: u32, y: u32, zoom: u32) {
        let z = zoom / 3;
        for (b, a) in (0..z).flat_map(|b| (0..z).map(move |a| (b, a))) {
            let (px, py) = (x + i.hot.0 * zoom + z + a, y + i.hot.1 * zoom + z + b);
            self.0.bgra[((py * self.0.w + px) * 4) as usize..][..3].copy_from_slice(&[60, 30, 255]);
        }
    }
    fn keep(&self, to: &Path, name: &str) {
        std::fs::write(to.join(format!("{name}.png")), png::encode(&self.0).expect("it can be written as PNG")).expect("the picture can be written");
        println!("{name}");
    }
}
const GROUNDS: [[u8; 3]; 5] = [[255; 3], [0xe9, 0xeb, 0xf0], [0x1c, 0x1d, 0x22], [0; 3], [0x3a, 0x7b, 0xd5]];

fn main() {
    let to = std::env::args().nth(1).map_or_else(|| PathBuf::from("target/pics"), PathBuf::from);
    std::fs::create_dir_all(&to).expect("the folder can be made");
    // SAFETY: once, on this thread, for writing PNG files.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    let word = std::env::args().nth(2);
    for (set, name, _) in STYLES.iter().filter(|s| word.as_ref().is_none_or(|w| w == s.1)) {
        sheets(&to.join(name), *set);
    }
}
fn sheets(to: &Path, set: Style) {
    std::fs::create_dir_all(to).expect("the folder can be made");
    let accents = [Colours::WHITE, Colours::BLACK, Colours::of([0x8b, 0x7c, 0xff])];
    for size in [32u32, 40, 48, 64, 96] {
        let cell = size + size / 4;
        let (w, h) = (cell * ALL.len() as u32, cell * (GROUNDS.len() * accents.len()) as u32);
        let mut s = Sheet::new(w, h, |_, y| GROUNDS[(y / cell) as usize / accents.len()]);
        for (n, i) in ALL.iter().flat_map(|shape| accents.map(|c| draw(set, *shape, size, c, true).remove(0))).enumerate() {
            let (n, colour) = ((n / accents.len()) as u32, n % accents.len());
            for ground in 0..GROUNDS.len() {
                s.put(&i, n * cell + size / 8, (ground * accents.len() + colour) as u32 * cell + size / 8, 1);
            }
        }
        s.keep(to, &format!("pointers-{}", size * 100 / 32));
    }
    // Enlarged, one pixel as many, with the hot spot marked.
    for (size, zoom) in [(32u32, 8u32), (48, 6), (96, 3), (256, 1)] {
        let cell = size * zoom + 8;
        let mut s = Sheet::new(cell * 6, cell * 3, |x, y| if (x / cell + y / cell) % 2 == 0 { [0xf4, 0xf4, 0xf6] } else { [0x2a, 0x4a, 0x66] });
        for (n, shape) in ALL.iter().enumerate() {
            let (x, y) = (n as u32 % 6 * cell + 4, n as u32 / 6 * cell + 4);
            let i = &draw(set, *shape, size, if n % 5 == 4 { Colours::BLACK } else { Colours::WHITE }, true)[0];
            s.put(i, x, y, zoom);
            if zoom > 2 {
                s.mark(i, x, y, zoom);
            }
        }
        s.keep(to, &format!("pointers-enlarged-{size}"));
    }
    for shape in [Shape::Wait, Shape::Starting] {
        let all = draw(set, shape, 64, Colours::WHITE, false);
        let mut s = Sheet::new(72 * 12, 72 * 3, |_, y| if y < 108 { [0xf4, 0xf4, 0xf6] } else { [0x20, 0x20, 0x24] });
        all.iter().enumerate().for_each(|(n, i)| s.put(i, n as u32 % 12 * 72 + 4, n as u32 / 12 * 72 + 4, 1));
        s.keep(to, &format!("pointers-steps-{shape:?}").to_lowercase());
    }
}
