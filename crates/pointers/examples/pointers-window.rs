//! The window in every state as a PNG file: `cargo run -p mantel-pointers --example pointers-window -- <folder>`. It opens none.
use mantel_capture::png;
use mantel_capture::shots::Picture;
use mantel_kit::compose::{Gfx, Painter};
use mantel_kit::shapes::color::rgb;
use mantel_kit::shapes::rect;
use mantel_kit::window::title_area;
use mantel_kit::{offscreen, system, Contrast, State as Ui_, Tokens, Ui};
use mantel_pointers::app::Face;
use mantel_pointers::page::{Do, Page, SIZE};
use mantel_pointers::plan::*;
use mantel_pointers::shapes::Style;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

fn main() -> windows::core::Result<()> {
    let to = std::env::args().nth(1).map_or_else(|| PathBuf::from("target/pics"), PathBuf::from);
    std::fs::create_dir_all(&to).expect("the folder can be made");
    let _drawing = system::prepare_thread()?;
    let gfx = Gfx::new()?;
    let words = ["Minimise", "Maximise", "Restore", "Close"].map(String::from);
    let on = |colour, size| Settings { on: true, instead: false, set: Style::default(), colour, size };
    let instead = |s| Settings { instead: true, ..s };
    let plain = Facts::default();
    let own = Facts { own: true, base: 48, ..plain };
    let (dark, light) = (Tokens::new(true, rgb(0x8b7cff)), Tokens::new(false, rgb(0x2f6fe0)));
    for (name, t, scale, s, f, trouble) in [
        ("dark-off", dark, 1.0, Settings::default(), plain, None),
        ("light-black", light, 1.5, Settings { set: Style::Classic, ..on(Colour::Black, Size::Large) }, plain, None),
        ("dark-accent", dark, 1.5, Settings { set: Style::Dot, ..on(Colour::Accent, Size::Windows) }, plain, None),
        ("light-own", light, 1.0, on(Colour::White, Size::Windows), own, None),
        ("dark-own", dark, 1.5, on(Colour::Accent, Size::Windows), own, None),
        ("light-instead", light, 1.0, instead(on(Colour::White, Size::Windows)), own, None),
        ("dark-instead", dark, 1.5, instead(on(Colour::Accent, Size::Windows)), own, None),
        ("light-remote", light, 1.0, instead(on(Colour::White, Size::Windows)), Facts { remote: true, ..own }, None),
        ("dark-large-text", dark.with_text_scale(2.0), 1.0, on(Colour::White, Size::Larger), own, None),
        ("contrast", dark.with_contrast(Contrast::sample()), 1.0, on(Colour::White, Size::Normal), Facts { contrast: true, ..plain }, None),
        ("dark-trouble", dark, 1.0, on(Colour::White, Size::Normal), plain, Some("Windows did not take the pointers.".to_string())),
    ] {
        let accent = t.palette.accent;
        let f = Facts { accent: [accent.r, accent.g, accent.b].map(|v| (v * 255.0) as u8), dpi: (96.0 * scale) as u32, ..f };
        let face = Face { settings: s, state: decide(&s, &f), offered: offered(&s, &f), look: look(&s, &f), trouble };
        let mut page = Page::new(Rc::new(RefCell::new(face)), Box::new(|_, _| {}), Box::new(|| {}));
        let k = 1.0 + (t.text_scale - 1.0) * 0.6;
        let size = (SIZE.0 * k, SIZE.1 * k);
        let back = |p: &mut Painter| p.fill(rect(0.0, 0.0, size.0, size.1), 0.0, if t.palette.dark { rgb(0x202024) } else { rgb(0xf4f4f6) });
        let view = &mut |ui: &mut Ui<Do>| {
            let a = title_area(ui, size, "Mouse pointers", &words, false, false);
            page.draw(ui, a);
        };
        let (bgra, _) = offscreen::picture(&gfx, &t, &mut Ui_::default(), size, scale, 1_800_000_000_000, &back, view)?;
        let p = Picture { w: (size.0 * scale).ceil() as u32, h: (size.1 * scale).ceil() as u32, bgra };
        std::fs::write(to.join(format!("window-{name}.png")), png::encode(&p)?).expect("the picture can be written");
        println!("{name}");
    }
    Ok(())
}
