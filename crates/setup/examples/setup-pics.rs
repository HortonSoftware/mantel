//! Every state as a PNG file: `cargo run -p mantel-setup --example setup-pics -- <folder>`. It opens no window and looks at nothing installed.
use mantel_capture::png;
use mantel_capture::shots::Picture;
use mantel_kit::compose::{Gfx, Painter};
use mantel_kit::shapes::color::rgb;
use mantel_kit::shapes::rect;
use mantel_kit::window::title_area;
use mantel_kit::{offscreen, system, State, Tokens, Ui};
use mantel_setup::page::{Do, Now, Page, SIZE};
use mantel_setup::takeover::App;
use std::path::PathBuf;

fn main() -> windows::core::Result<()> {
    let to = std::env::args().nth(1).map_or_else(|| PathBuf::from("target/pics"), PathBuf::from);
    std::fs::create_dir_all(&to).expect("the folder can be made");
    let _drawing = system::prepare_thread()?;
    let gfx = Gfx::new()?;
    let words = ["Minimise", "Maximise", "Restore", "Close"].map(String::from);
    let v = |s: &str| Some(s.to_string());
    let both = Now { installed: v("0.6.0"), here: None, smooth: true, toru: true, taken: vec![] };
    let mut pages = vec![
        ("new", Page::new(Now { installed: None, here: v("0.6.0"), ..both.clone() })),
        ("installed", Page::new(both.clone())),
        ("update", Page::new(Now { here: v("0.7.0"), taken: vec![App::Smooth, App::Toru], ..both.clone() })),
        ("without-smooth", Page::new(both.clone())),
        ("busy", Page::new(both.clone())),
        ("failed", Page::new(both.clone())),
        ("removed", Page::new(both)),
    ];
    pages[2].1.sure = true;
    pages[3].1.smooth = false;
    pages[4].1.work.lock().unwrap().busy = Some("Copying the pictures and clips of Toru".into());
    pages[5].1.work.lock().unwrap().said = Some((false, "Toru does not quit. Close what is open in it and try again. Everything is as it was.".into()));
    {
        let mut w = pages[6].1.work.lock().unwrap();
        (w.over, w.said) = (true, Some((true, "Mantel is removed.".into())));
    }
    for (name, page) in &mut pages {
        for (look, dark, text) in [("dark", true, 1.0), ("light", false, 1.0), ("dark-large-text", true, 1.8)] {
            let t = Tokens::new(dark, rgb(if dark { 0x8b7cff } else { 0x2f6fe0 })).with_text_scale(text);
            let back = |p: &mut Painter| p.fill(rect(0.0, 0.0, SIZE.0, SIZE.1), 0.0, if dark { rgb(0x202024) } else { rgb(0xf4f4f6) });
            let view = &mut |ui: &mut Ui<Do>| {
                let a = title_area(ui, SIZE, "Mantel Setup", &words, false, true);
                page.draw(ui, a);
            };
            let (bgra, _) = offscreen::picture(&gfx, &t, &mut State::default(), SIZE, 1.0, 1_800_000_000_000, &back, view)?;
            std::fs::write(to.join(format!("setup-{name}-{look}.png")), png::encode(&Picture { w: SIZE.0 as u32, h: SIZE.1 as u32, bgra })?).expect("it can be written");
        }
    }
    Ok(())
}
