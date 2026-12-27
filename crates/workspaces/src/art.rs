//! The arrangement as a small picture: the screens as they stand, and on them the windows. In a window the kit paints it; for the bar it
//! is a file, made here without anything of Windows.
use crate::geom::{Area, Screen};
use crate::set::{Set, State};
use mantel_kit::shapes::color::Color;
use mantel_kit::shapes::{rect, Rect};
use std::path::{Path, PathBuf};

/// The screens and, the hindmost first, the windows, each with the place in the set, from 0 to 1 across all screens.
pub struct Map {
    /// Width by height.
    pub ratio: f32,
    pub screens: Vec<Rect>,
    pub windows: Vec<(usize, Rect)>,
}

pub fn map(set: &Set) -> Map {
    map_of(&set.screens, set.items.iter().enumerate().filter_map(|(i, item)| item.place.map(|p| (i, p))).collect())
}
fn map_of(screens: &[Screen], mut places: Vec<(usize, crate::set::Place)>) -> Map {
    let (l, t) = (screens.iter().map(|s| s.area.x).min().unwrap_or(0), screens.iter().map(|s| s.area.y).min().unwrap_or(0));
    let (r, b) = (screens.iter().map(|s| s.area.right()).max().unwrap_or(1), screens.iter().map(|s| s.area.bottom()).max().unwrap_or(1));
    let (w, h) = ((r - l).max(1) as f32, (b - t).max(1) as f32);
    let part = |a: &Area| rect((a.x - l) as f32 / w, (a.y - t) as f32 / h, a.w as f32 / w, a.h as f32 / h);
    // The front one is the first of a set.
    places.reverse();
    let windows = places
        .into_iter()
        .filter(|(_, p)| !p.hidden)
        .filter_map(|(i, p)| {
            let s = screens.get(p.screen)?;
            let a = match p.state {
                State::Max => s.work,
                State::Full => s.area,
                State::Normal => {
                    // What hangs over the edge of all screens cannot be drawn.
                    let (x, y) = (p.area.x.max(l), p.area.y.max(t));
                    crate::geom::area(x, y, p.area.right().min(r) - x, p.area.bottom().min(b) - y)
                }
            };
            (a.w > 0 && a.h > 0).then(|| (i, part(&a)))
        })
        .collect();
    Map { ratio: w / h, screens: screens.iter().map(|s| part(&s.area)).collect(), windows }
}
impl Map {
    /// As large as it gets within `r`, in the middle.
    pub fn fit(&self, r: Rect) -> Rect {
        let w = r.w.min(r.h * self.ratio);
        r.center(w, w / self.ratio)
    }
}
/// A part of the map within `r`, with a gap around it so that neighbours stay apart.
pub fn within(r: Rect, part: &Rect, gap: f32) -> Rect {
    rect(r.x + part.x * r.w, r.y + part.y * r.h, part.w * r.w, part.h * r.h).inset(gap, gap)
}

const SIZE: usize = 96;

/// For a square of 30 units. Screens beside each other would be a thin line in it, so they may get up to twice as high as they are.
fn pixels(map: &Map, accent: Color) -> Vec<u8> {
    let mut b = vec![0f32; SIZE * SIZE * 4];
    let mut fill = |r: Rect, c: Color| {
        for y in (r.y.max(0.0) as usize)..(r.bottom().ceil() as usize).min(SIZE) {
            for x in (r.x.max(0.0) as usize)..(r.right().ceil() as usize).min(SIZE) {
                let part = |a: f32, from: f32, to: f32| ((a + 1.0).min(to) - a.max(from)).clamp(0.0, 1.0);
                let a = c.a * part(x as f32, r.x, r.right()) * part(y as f32, r.y, r.bottom());
                let p = &mut b[(y * SIZE + x) * 4..][..4];
                for (v, c) in p.iter_mut().zip([c.r, c.g, c.b, 1.0]) {
                    *v = c * a + *v * (1.0 - a);
                }
            }
        }
    };
    let (all, wide) = (SIZE as f32 - 8.0, map.ratio.max(0.1));
    let (w, h) = (all.min(all * wide), all.min(all / wide));
    let h = (h * 2.0).min(all * 0.7).max(h);
    let r = rect(0.0, 0.0, SIZE as f32, SIZE as f32).center(w, h);
    let grey = Color { r: 0.5, g: 0.5, b: 0.55, a: 0.55 };
    for s in &map.screens {
        fill(within(r, s, 1.5), grey);
    }
    for (_, a) in &map.windows {
        let a = within(r, a, 2.5);
        fill(a.inset(-1.0, -1.0), Color { r: 0.1, g: 0.1, b: 0.12, a: 0.6 });
        fill(a, Color { a: 1.0, ..accent });
    }
    // The colour of a pixel without how much of it there is.
    b.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]].map(|v| (if p[3] > 0.0 { v / p[3] } else { 0.0 } * 255.0).round() as u8).into_iter().chain([(p[3] * 255.0).round() as u8])).collect()
}

/// A PNG file of these pixels, not packed: it is small, and nothing is needed for it.
pub fn png(rgba: &[u8], w: usize) -> Vec<u8> {
    let mut raw = vec![];
    for row in rgba.chunks_exact(w * 4) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = vec![0x78, 0x01];
    let mut parts = raw.chunks(0xffff).peekable();
    while let Some(p) = parts.next() {
        z.push(parts.peek().is_none() as u8);
        z.extend((p.len() as u16).to_le_bytes());
        z.extend((!(p.len() as u16)).to_le_bytes());
        z.extend_from_slice(p);
    }
    let (a, b) = raw.iter().fold((1u32, 0u32), |(a, b), v| ((a + *v as u32) % 65521, (b + a + *v as u32) % 65521));
    z.extend((b << 16 | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8], data: &[u8]| {
        out.extend((data.len() as u32).to_be_bytes());
        let body = [kind, data].concat();
        out.extend_from_slice(&body);
        out.extend(crc(&body).to_be_bytes());
    };
    let size = |v: usize| (v as u32).to_be_bytes();
    chunk(b"IHDR", &[&size(w)[..], &size(rgba.len() / 4 / w), &[8, 6, 0, 0, 0]].concat());
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}
fn crc(b: &[u8]) -> u32 {
    !b.iter().fold(!0u32, |c, v| (0..8).fold(c ^ *v as u32, |c, _| if c & 1 != 0 { 0xedb88320 ^ (c >> 1) } else { c >> 1 }))
}

/// The pictures of these sets in `folder`, each made once. Those of others are taken away. None: it could not be written.
pub fn files(folder: &Path, sets: &[&Set], accent: Color) -> Vec<Option<PathBuf>> {
    let _ = std::fs::create_dir_all(folder);
    let mut names = vec![];
    let out = sets
        .iter()
        .map(|s| {
            let px = pixels(&map(s), accent);
            // Its name follows from what is on it, so the bar never shows an old one.
            let name = format!("{:016x}.png", px.iter().fold(0xcbf29ce484222325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100000001b3)));
            let file = folder.join(&name);
            names.push(name);
            (file.is_file() || std::fs::write(&file, png(&px, SIZE)).is_ok()).then_some(file)
        })
        .collect();
    for e in std::fs::read_dir(folder).into_iter().flatten().flatten().filter(|e| !names.iter().any(|n| e.file_name() == n.as_str())) {
        let _ = std::fs::remove_file(e.path());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::area;
    use crate::matching::tests::{item, set};

    #[test]
    fn the_map_shows_what_can_be_seen() {
        let mut s = set(vec![item("a.exe", "", area(-1920, 40, 960, 1040)), item("b.exe", "", area(0, 0, 100, 100)), item("c.exe", "", area(9000, 0, 100, 100))]);
        s.items[1].place.as_mut().unwrap().state = State::Max;
        let m = map(&s);
        assert_eq!((m.screens.len(), m.windows.iter().map(|w| w.0).collect::<Vec<_>>()), (3, vec![1, 0]), "the front one last");
        assert!((m.windows[0].1.w - 2560.0 / 6400.0).abs() < 0.001 && m.windows[1].1.x == 0.0);
        s.items[0].place.as_mut().unwrap().hidden = true;
        assert_eq!(map(&s).windows.len(), 1);
        assert!(map(&Set::default()).screens.is_empty());
    }
    #[test]
    fn pictures_are_made_once_and_old_ones_go() {
        let dir = std::env::temp_dir().join(format!("mantel-workspaces-art-{}", std::process::id()));
        let (a, b) = (set(vec![item("a.exe", "", area(0, 40, 900, 600))]), set(vec![]));
        let two = files(&dir, &[&a, &b], Color::WHITE);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        let one = files(&dir, &[&a], Color::WHITE);
        assert_eq!((one[0].clone(), std::fs::read_dir(&dir).unwrap().count()), (two[0].clone(), 1));
        assert!(std::fs::read(one[0].as_ref().unwrap()).unwrap().starts_with(b"\x89PNG"));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(crc(b"IEND"), 0xae426082);
    }
}
