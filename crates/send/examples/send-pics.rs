//! Pictures of the window in all its states, light and dark, painted into memory. Nothing is shown.
//!
//! cargo run -p mantel-send --example send-pics [folder]
//!
//! Beside them it leaves `items-<state>.json`, which the bar can paint: mantel --render module out.png items=items-waiting.json

use mantel_kit::compose::{Gfx, Painter};
use mantel_kit::shapes::color::rgb;
use mantel_kit::window::{title_area, Options};
use mantel_kit::{offscreen, system, Contrast, Line, State, Tokens};
use mantel_protocol::json;
use mantel_send::post::{Done, Face, Going, Phase, Which};
use mantel_send::window::{size, Form};
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

fn main() -> Result<()> {
    let to = std::env::args().nth(1).map_or_else(|| PathBuf::from("target/pics"), PathBuf::from);
    std::fs::create_dir_all(&to).expect("the folder can be made");
    let _drawing = system::prepare_thread()?;
    let gfx = Gfx::new()?;
    let going = |name: &str, bytes, files, phase| Some(Going { name: name.into(), bytes, files, phase });
    // The id is the time.
    let done = |id: u64, sent, result| Done { id: mantel_send::post::now() - id * 60_000, sent, name: "harbour.jpg".into(), bytes: 3_400_000, result };
    let one = |p| Face { out: going("harbour.jpg", 3_400_000, None, p), ..Face::default() };
    let all = [
        ("send", Which::Send, Face::default()),
        ("send-over", Which::Send, Face::default()),
        ("send-waiting", Which::Send, one(Phase::Waiting("7-guitarist-revenge".into()))),
        ("send-asked", Which::Send, one(Phase::Asking)),
        ("send-moving", Which::Send, Face { out: going("Summer trip", 1_830_000_000, Some(212), Phase::Moving(640_000_000, 1_830_000_000)), ..Face::default() }),
        ("send-done", Which::Send, Face { done: vec![done(1, true, Ok(None))], ..Face::default() }),
        ("send-failed", Which::Send, Face { done: vec![done(1, true, Err("The other side entered a wrong code. Send it again with a new one.".into()))], ..Face::default() }),
        ("receive", Which::Receive, Face::default()),
        ("receive-wrong", Which::Receive, Face::default()),
        ("receive-looking", Which::Receive, Face { inn: going("", 0, None, Phase::Starting), ..Face::default() }),
        ("receive-asked", Which::Receive, Face { inn: going("Summer trip", 1_830_000_000, Some(212), Phase::Asking), ..Face::default() }),
        ("receive-moving", Which::Receive, Face { inn: going("Summer trip", 1_830_000_000, Some(212), Phase::Moving(640_000_000, 1_830_000_000)), ..Face::default() }),
        ("receive-done", Which::Receive, Face { done: vec![done(1, false, Ok(Some("C:/made up/harbour.jpg".into())))], ..Face::default() }),
    ];
    for (name, _, face) in &all {
        let sent = json!({ "id": "send", "name": "Send Files", "items": mantel_send::show::value(face) });
        std::fs::write(to.join(format!("items-{name}.json")), sent.to_string()).expect("the file can be written");
    }
    for (theme, dark, contrast, text) in [("dark", true, false, 1.0), ("light", false, false, 1.0), ("contrast", true, true, 1.0), ("large", true, false, 1.75)] {
        let mut t = Tokens::new(dark, rgb(0x8b7cff)).with_text_scale(text);
        if contrast {
            t = t.with_contrast(Contrast::sample());
        }
        for (name, page, face) in &all {
            let mut form = Form::new(*page);
            let mut st = State::default();
            match *name {
                "send-over" => form.over = true,
                "receive-wrong" => {
                    (form.code, form.wrong) = (Line::new("guitarist"), Some("This is not a code.".into()));
                    form.code.go(9, false);
                    st.set_focus("code", true);
                }
                _ => {}
            }
            let (s, scale, o) = (size(text), 1.5, Options::default());
            let px = offscreen::picture(&gfx, &t, &mut st, s, scale, 0, &|p| wall(p, dark), &mut |ui| {
                let area = title_area(ui, s, "Send Files", &o.words, false, false);
                form.view(ui, face, area);
            })?
            .0;
            png(&to.join(format!("{name}-{theme}.png")), (s.0 * scale).ceil() as u32, (s.1 * scale).ceil() as u32, &px)?;
        }
    }
    Ok(())
}

fn wall(p: &mut Painter, dark: bool) {
    let a = p.area();
    let (one, two) = if dark { (rgb(0x23304f), rgb(0x5a3a63)) } else { (rgb(0xcfe0f4), rgb(0xf1dccb)) };
    p.fill_gradient(a, 0.0, &[(0.0, one), (1.0, two)], false);
}

fn png(to: &Path, w: u32, h: u32, bgra: &[u8]) -> Result<()> {
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let s = f.CreateStream()?;
        s.InitializeFromFilename(&HSTRING::from(to), GENERIC_WRITE.0)?;
        let e = f.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        e.Initialize(&s, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        e.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.unwrap();
        frame.Initialize(None)?;
        frame.SetSize(w, h)?;
        frame.SetPixelFormat(&mut GUID_WICPixelFormat32bppBGRA.clone())?;
        frame.WritePixels(h, w * 4, bgra)?;
        frame.Commit()?;
        e.Commit()?;
    }
    println!("{}", to.display());
    Ok(())
}
