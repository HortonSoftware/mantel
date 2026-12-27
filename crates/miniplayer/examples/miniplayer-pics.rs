//! Pictures of the setup window, painted into memory. Nothing is shown. The controls on the video are pictured by `tests/browser.rs`.
//!
//! cargo run -p mantel-miniplayer --example miniplayer-pics [folder]
//!
//! Beside them it leaves `items-miniplayer.json`, which the bar can paint: mantel --render home out.png items=items-miniplayer.json
use mantel_browser::native::Browser;
use mantel_browser::setup::{size, Do, Form};
use mantel_kit::compose::Gfx;
use mantel_kit::shapes::color::rgb;
use mantel_kit::window::{title_area, Options};
use mantel_kit::{offscreen, system, State, Tokens};
use mantel_miniplayer::player::Face;
use mantel_protocol::json;
use std::path::PathBuf;

fn main() -> windows::core::Result<()> {
    let to = std::env::args().nth(1).map_or_else(|| PathBuf::from("target/pics"), PathBuf::from);
    std::fs::create_dir_all(&to).expect("the folder can be made");
    let items = mantel_miniplayer::module::items(Face { joined: true, can: true, out: false }, true);
    std::fs::write(to.join("items-miniplayer.json"), json!({ "id": "miniplayer", "name": "Mini player", "items": items }).to_string()).expect("the file can be written");
    let _drawing = system::prepare_thread()?;
    let gfx = Gfx::new()?;
    for (name, dark, text, step) in [
        ("dark", true, 1.0, None),
        ("light", false, 1.0, None),
        ("large", true, 1.75, None),
        ("opened", false, 1.0, Some(Do::Open)),
        ("folder", true, 1.0, Some(Do::CopyFolder)),
        ("done", true, 1.0, Some(Do::Close)),
        ("done-light", false, 1.0, Some(Do::Close)),
    ] {
        let chrome = Browser { name: "Chrome", page: "chrome://extensions", program: Some("chrome.exe".into()) };
        let t = Tokens::new(dark, rgb(0x4cc2ff)).with_text_scale(text);
        let mut form = Form::new(chrome, r"C:\Programs\Mantel\modules\miniplayer\extension".into());
        form.copied = step;
        form.done = (step == Some(Do::Close)).then_some(mantel_miniplayer::module::DONE);
        let (s, scale, o) = (size(text), 1.5, Options::default());
        let px = offscreen::picture(&gfx, &t, &mut State::default(), s, scale, 0, &|p| p.fill(p.area(), 0.0, rgb(if dark { 0x202024 } else { 0xf2f2f5 })), &mut |ui| {
            let area = title_area(ui, s, "Mini player", &o.words, false, false);
            form.view(ui, area);
        })?
        .0;
        // A bitmap needs no library.
        let (w, h) = ((s.0 * scale).ceil() as u32, (s.1 * scale).ceil() as u32);
        std::fs::write(to.join(format!("miniplayer-setup-{name}.bmp")), bmp(w, h, &px)).expect("the file can be written");
    }
    Ok(())
}
fn bmp(w: u32, h: u32, bgra: &[u8]) -> Vec<u8> {
    let mut b = b"BM".to_vec();
    b.extend([54 + w * h * 4, 0, 54, 40, w, h.wrapping_neg(), 1 | 32 << 16, 0, 0, 0, 0, 0, 0].iter().flat_map(|v| v.to_le_bytes()));
    b.extend(bgra);
    b
}
