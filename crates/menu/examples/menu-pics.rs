//! The menu as PNG files: `cargo run -p mantel-menu --example menu-pics -- <folder>`. It opens no window and asks nobody for entries.
use mantel_kit::compose::{Gfx, Painter};
use mantel_kit::shapes::color::rgb;
use mantel_kit::shapes::rect;
use mantel_kit::{offscreen, system, Contrast, State, Tokens};
use mantel_menu::draw;
use mantel_menu::entry::{Entry, Pixels};
use mantel_menu::face::{self, Pics};
use mantel_menu::order::{arrange, own_under, At, Sheet, Wish};
use mantel_menu::ours::{lines, Looks, Things};
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::{GENERIC_WRITE, RECT};
use windows::Win32::Graphics::Gdi::{DrawTextW, DT_SINGLELINE, DT_VCENTER};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

fn entry(node: u32, raw: &str, verb: &str) -> Entry {
    Entry { node, verb: verb.into(), ..Entry::titled(raw) }
}
/// The sign of a program, as such programs bring one along.
fn sign(rgb: [u8; 3]) -> Option<Pixels> {
    let mut bgra = vec![];
    for y in 0..16i32 {
        for x in 0..16i32 {
            let inside = (x - 8).pow(2) + (y - 8).pow(2) < 50;
            bgra.extend(if inside { [rgb[2], rgb[1], rgb[0], 255] } else { [0; 4] });
        }
    }
    Some(Pixels { w: 16, h: 16, bgra })
}
fn file() -> Vec<Entry> {
    let line = |e: Entry| Entry { apart: true, ..e };
    let opens = |e: Entry| Entry { opens: true, ..e };
    vec![
        Entry { main: true, ..entry(1, "&Open", "open") },
        entry(2, "&Print", "print"),
        opens(Entry { picture: sign([0x2f, 0xbf, 0x71]), ..entry(3, "Harbour tools", "") }),
        Entry { picture: sign([0xf0, 0x8c, 0x4a]), ..entry(4, "Add to \"sail.zip\"", "") },
        opens(entry(5, "Open wit&h", "openas")),
        line(opens(entry(6, "&Give access to", "Windows.Share"))),
        entry(7, "Copy &as path", "copyaspath"),
        entry(8, "Restore previous &versions", "PreviousVersions"),
        opens(entry(9, "Se&nd to", "sendto")),
        line(entry(10, "Cu&t", "cut")),
        entry(11, "&Copy", "copy"),
        line(entry(12, "Create &shortcut", "link")),
        entry(13, "&Delete", "delete"),
        entry(14, "Rena&me", "rename"),
        line(entry(15, "P&roperties", "properties")),
    ]
}
/// As an old program paints its entry, for the grey menus of Windows, once with words that are known and once without.
fn painted() -> Vec<Entry> {
    let picture = draw::painted(170, 24, &mut |dc, r| {
        let mut words: Vec<u16> = "Painted by hand".encode_utf16().collect();
        // SAFETY: the text and the place live through the call.
        unsafe { DrawTextW(dc, &mut words, &mut RECT { left: 6, ..r }, DT_SINGLELINE | DT_VCENTER) };
    });
    let mut all = file();
    all.splice(2..2, [entry(20, "Painted, with words", ""), Entry { picture, ..entry(21, "x", "") }]);
    all
}
fn folder() -> Vec<Entry> {
    vec![
        entry(1, "&Paste", "paste"),
        Entry { off: true, ..entry(2, "Paste &shortcut", "pastelink") },
        entry(3, "&Undo Rename\tCtrl+Z", "undo"),
        Entry { apart: true, ..entry(4, "Open in &Terminal", "{9F156763-7844-4DC4-B2B1-901F640F5155}") },
        Entry { apart: true, opens: true, ..entry(5, "Ne&w", "New") },
        Entry { apart: true, ..entry(6, "P&roperties", "properties") },
    ]
}

fn main() -> Result<()> {
    let to = std::env::args().nth(1).map_or_else(|| PathBuf::from("target/pics"), PathBuf::from);
    std::fs::create_dir_all(&to).expect("the folder can be made");
    let _drawing = system::prepare_thread()?;
    let gfx = Gfx::new()?;
    let more = Wish { more: true, ..Wish::default() };
    let own = lines(Things { items: 1, real: true, folder: false, send: true, phone: true }, None);
    let of_file = arrange(&file(), &own, more);
    let hidden = ["Print".to_string(), "Give access to".into()];
    let everything = arrange(&file(), &own, Wish { hidden: &hidden, all: true, ..more });
    let view = Looks { look: Some(5), sort: Some((1, true)), ..Looks::default() };
    let back = lines(Things { items: 0, real: true, ..Things::default() }, Some(view));
    let of_folder = arrange(&folder(), &back, Wish { back: true, ..more });
    let kids = |name: &str| own_under(&back.iter().find(|l| l.text == name).expect("it is one of ours").kids);
    for dark in [true, false] {
        let look = if dark { "dark" } else { "light" };
        let t = Tokens::new(dark, rgb(if dark { 0x4cc2ff } else { 0x0067c0 }));
        let light = |at: At| move |s: &mut State| s.set_focus(face::id(at), true);
        save(&gfx, &to, &format!("menu-file-{look}"), &of_file, &t, 2.0, None, &|_| {})?;
        save(&gfx, &to, &format!("menu-folder-{look}"), &of_folder, &t, 1.5, None, &light(At::Line(0)))?;
        save(&gfx, &to, &format!("menu-sort-{look}"), &kids("Sort by"), &t, 2.0, None, &|_| {})?;
        save(&gfx, &to, &format!("menu-view-{look}"), &kids("View"), &t, 1.0, None, &light(At::Line(1)))?;
        save(&gfx, &to, &format!("menu-all-{look}"), &everything, &t, 1.0, None, &light(At::Quick(2)))?;
        save(&gfx, &to, &format!("menu-painted-{look}"), &arrange(&painted(), &own, more), &t, 1.5, None, &|_| {})?;
        // On a low screen there is more than fits.
        save(&gfx, &to, &format!("menu-low-{look}"), &of_file, &t, 1.0, Some(260.0), &|_| {})?;
    }
    let t = Tokens::new(true, rgb(0x4cc2ff));
    save(&gfx, &to, "menu-large-text", &of_file, &t.with_text_scale(1.75), 1.0, None, &|_| {})?;
    save(&gfx, &to, "menu-contrast", &of_file, &t.with_contrast(Contrast::sample()), 1.0, None, &|s| s.set_focus(face::id(At::Line(1)), true))
}
#[allow(clippy::too_many_arguments)]
fn save(gfx: &Gfx, to: &Path, name: &str, s: &Sheet, t: &Tokens, k: f32, most: Option<f32>, set: &dyn Fn(&mut State)) -> Result<()> {
    let pics = Pics::of(s);
    let mut size = (0.0, 0.0);
    offscreen::record::<At>(gfx, t, &mut State::default(), 0, &mut |ui| size = face::size(ui, s, &pics))?;
    size.1 = most.map_or(size.1, |m| size.1.min(m));
    let mut st = State::default();
    set(&mut st);
    let ground = if t.palette.dark { rgb(0x25262b) } else { rgb(0xf4f4f6) };
    let (bgra, _) = offscreen::picture(gfx, t, &mut st, size, k, 0, &|p: &mut Painter| p.fill(rect(0.0, 0.0, size.0, size.1), 8.0, ground), &mut |ui| face::draw(ui, s, &pics, size, "Menu"))?;
    let (w, h) = ((size.0 * k).ceil() as u32, (size.1 * k).ceil() as u32);
    // SAFETY: the pixels are as many as is said.
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = f.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(to.join(format!("{name}.png")).as_path()), GENERIC_WRITE.0)?;
        let e = f.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        e.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        e.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.expect("it was made");
        frame.Initialize(None)?;
        frame.SetSize(w, h)?;
        let b = f.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppPBGRA, w * 4, &bgra)?;
        let c = f.CreateFormatConverter()?;
        c.Initialize(&b, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        frame.SetPixelFormat(&mut GUID_WICPixelFormat32bppBGRA.clone())?;
        frame.WriteSource(&c, std::ptr::null())?;
        frame.Commit()?;
        e.Commit()?;
    }
    println!("{name} {w}x{h}");
    Ok(())
}
