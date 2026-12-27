//! Paints every control into PNG files, without a window: `cargo run -p mantel-kit --example gallery -- <folder>`.
use mantel_kit::compose::{Gfx, Painter};
use mantel_kit::glyph::NAMES;
use mantel_kit::record::Range;
use mantel_kit::shapes::color::{rgb, Color};
use mantel_kit::shapes::{rect, Rect};
use mantel_kit::window::title_area;
use mantel_kit::{offscreen, system, Button, Contrast, Corner, Field, Fill, Glyph, Height, Ink, Key, Level, MenuLine, Mods, Row, Rows, Space, State, Tokens, Tone, Type, Ui};
use std::path::{Path, PathBuf};
use windows::core::{Result, HSTRING};
use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

/// Any time will do, as long as it is the same one every time.
const NOW: u64 = 1_800_000_000_000;

#[derive(Clone, Copy, PartialEq)]
struct Do(usize);

fn main() -> Result<()> {
    let to = std::env::args().nth(1).map_or_else(|| PathBuf::from("target/gallery"), PathBuf::from);
    std::fs::create_dir_all(&to).expect("the folder can be made");
    let _drawing = system::prepare_thread()?;
    let gfx = Gfx::new()?;
    let accent = rgb(0x8b7cff);
    let (dark, light) = (Tokens::new(true, accent), Tokens::new(false, accent));
    let looks = [("dark", dark), ("light", light), ("contrast", dark.with_contrast(Contrast::sample()))];
    gfx.shared.cut();
    for (name, t) in &looks {
        for scale in [1.0, 1.5, 2.0] {
            let file = format!("controls-{name}-{:.0}.png", scale * 100.0);
            save(&gfx, t, &mut State::default(), (1000.0, 760.0), scale, &to.join(file), &mut |ui| controls(ui))?;
        }
        states(&gfx, name, t, &to)?;
    }
    for k in [1.5, 2.25] {
        let t = dark.with_text_scale(k);
        let size = (1000.0 * (1.0 + (k - 1.0) * 0.62), 760.0 * (1.0 + (k - 1.0) * 0.72));
        save(&gfx, &t, &mut State::default(), size, 1.0, &to.join(format!("controls-dark-text-{:.0}.png", k * 100.0)), &mut |ui| controls(ui))?;
    }
    save(&gfx, &dark, &mut State::default(), (900.0, 560.0), 1.5, &to.join("glyphs-dark-150.png"), &mut |ui| glyphs(ui))?;
    println!("cut short: {:?}", gfx.shared.cut());
    Ok(())
}

/// The same page as somebody works on it.
fn states(gfx: &Gfx, name: &str, t: &Tokens, to: &Path) -> Result<()> {
    let size = (760.0, 520.0);
    let shot = |what: &str, st: &mut State, menu: bool| save(gfx, t, st, size, 1.5, &to.join(format!("states-{what}-{name}-150.png")), &mut |ui| page(ui, menu));
    let rec = |st: &mut State, menu: bool| offscreen::record(gfx, t, st, NOW, &mut |ui| page(ui, menu));
    // The keyboard goes down a long list.
    let mut st = State::default();
    st.set_focus("search", true);
    for key in [Key::Tab, Key::PageDown, Key::PageDown, Key::Down] {
        let r = rec(&mut st, false)?;
        st.key(&r, key, Mods::default());
    }
    shot("list", &mut st, false)?;
    // A menu opened by the keyboard, two lines down.
    let r = rec(&mut st, true)?;
    st.key(&r, Key::Down, Mods::default());
    shot("menu", &mut st, true)?;
    // Typing, while the pointer is over a button.
    let mut st = State::default();
    let r = rec(&mut st, false)?;
    let field = r.spot("search".into()).unwrap().area;
    st.pointer_down(&r, field.cx(), field.cy(), Mods::default());
    st.pointer_up(&r, field.cx(), field.cy());
    let b = r.spot("new".into()).unwrap().area;
    st.pointer_move(&r, b.cx(), b.cy());
    shot("field", &mut st, false)
}

fn page(ui: &mut Ui<Do>, menu: bool) {
    let words = ["Minimise", "Maximise", "Restore", "Close"].map(String::from);
    let mut a = title_area(ui, (760.0, 520.0), "Library", &words, false, true);
    a = rect(a.x + 16.0, a.y + 4.0, a.w - 32.0, a.h - 20.0);
    let mut top = a.cut_top(ui.t.height(Height::Field));
    let new = Button::primary("New").glyph("plus");
    let w = ui.button_width(&new);
    ui.button("new", top.cut_right(w), new, Do(0));
    top.cut_right(8.0);
    ui.field("search", top, Field { label: "Search", hint: "Search files", text: "harbour", caret: 7, select: Some((0, 4)), glyph: Some("search".into()), ..Default::default() }, Do(1));
    a.cut_top(12.0);
    let h = ui.row_height(true);
    ui.list("files", rect(a.x, a.y, a.w - 10.0, a.h), "Files", Rows { count: 5000, height: h, gap: 2.0, key: &|i| i as u64 }, |ui, i, id, r| {
        let (title, detail) = (format!("Recording {}", 5000 - i), format!("{} minutes", 3 + i % 50));
        let row = Row { title: &title, detail: &detail, glyph: Some(if i % 3 == 0 { "picture" } else { "video" }.into()), meta: "4:00 PM", chosen: i == 2, end: 64.0, ..Default::default() };
        ui.row(id, r, row, Some(Do(i)), |ui, end| {
            let [one, two] = [0.0, 32.0].map(|x| rect(end.x + x, end.cy() - 15.0, 30.0, 30.0));
            ui.icon_button(id.with(1), one, "share", "Share", false, Do(2));
            ui.icon_button(id.with(2), two, "trash", "Delete", false, Do(3));
        });
    });
    if menu {
        let lines = lines();
        let (w, h) = ui.menu_size(&lines);
        let r = rect(430.0, 150.0, w, h);
        ui.popup("more", r, Do(9), |ui| ui.menu("menu", r, "Recording", &lines, Do));
    }
}

fn lines() -> Vec<MenuLine<'static>> {
    vec![
        MenuLine { glyph: Some("open".into()), keys: "Enter", ..MenuLine::new("Open") },
        MenuLine { glyph: Some("copy".into()), keys: "Ctrl+C", ..MenuLine::new("Copy") },
        MenuLine { checked: true, ..MenuLine::new("Keep for good") },
        MenuLine { glyph: Some("send".into()), disabled: true, ..MenuLine::new("Send to phone") },
        MenuLine { glyph: Some("trash".into()), keys: "Del", danger: true, apart: true, ..MenuLine::new("Delete") },
    ]
}

fn controls(ui: &mut Ui<Do>) {
    let t = *ui.t;
    let size = ui_size(&t);
    let a = rect(0.0, 0.0, size.0, size.1).inset(24.0, 20.0);
    let columns = a.columns(2, 28.0);
    let (mut l, mut r) = (columns[0], columns[1]);
    let gap = t.space(Space::Gap);

    for (s, ty) in [("Display 4:00 PM", Type::Display), ("Title", Type::Title), ("Heading", Type::Heading), ("Strong", Type::Strong), ("Body", Type::Body), ("Caption", Type::Caption)] {
        let line = l.cut_top(t.line(ty) + 2.0);
        ui.text(line, s, ty, if ty == Type::Caption { Ink::Dim } else { Ink::Text });
    }
    l.cut_top(gap);

    let h = t.height(Height::Control);
    let buttons = [Button::primary("Save").glyph("save"), Button::new("Cancel"), Button::danger("Delete").glyph("trash"), Button::new("Not now").disabled(true)];
    let mut line = l.cut_top(h);
    for (i, b) in buttons.into_iter().enumerate() {
        let w = ui.button_width(&b);
        ui.button(format!("button{i}").as_str(), line.cut_left(w), b, Do(i));
        line.cut_left(t.space(Space::Tight));
    }
    l.cut_top(gap);
    let mut line = l.cut_top(h);
    for (g, name) in [("camera", "Capture"), ("record", "Record"), ("edit", "Draw"), ("pin", "Pin"), ("settings", "Settings"), ("no-such-glyph", "Unknown")] {
        ui.icon_button(name, line.cut_left(h), g, name, false, Do(0));
    }
    ui.icon_button("off", line.cut_left(h), "trash", "Delete", true, Do(0));
    l.cut_top(gap);
    ui.choice("choice", l.cut_top(t.height(Height::Choice)), "Area", &["Screen", "Window", "Area"], 1, Do(0));
    l.cut_top(gap);
    let range = |value| Range { value, min: 0.0, max: 1.0, step: 0.0 };
    ui.slider("volume", l.cut_top(h), "Volume", Some("sound".into()), range(0.6), Do(0));
    l.cut_top(t.space(Space::Tight));
    ui.slider("low", l.cut_top(h), "Brightness", Some("sun".into()), range(0.0), Do(0));
    l.cut_top(gap);
    let fh = t.height(Height::Field);
    ui.field("empty", l.cut_top(fh), Field { label: "Search", hint: "Search files", glyph: Some("search".into()), ..Default::default() }, Do(0));
    l.cut_top(t.space(Space::Tight));
    let two = l.cut_top(fh).columns(2, 8.0);
    ui.field("name", two[0], Field { label: "Name", text: "Harbour at eight", ..Default::default() }, Do(0));
    ui.field("secret", two[1], Field { label: "Password", text: "not a secret", secret: true, ..Default::default() }, Do(0));
    l.cut_top(gap);
    let d = 44.0 * t.text_scale.min(1.6);
    let mut line = l.cut_top(d);
    for (id, level, s) in [("r1", Level::Share(0.25), "25"), ("r2", Level::Share(0.84), "84"), ("r3", Level::Busy, "")] {
        ui.ring(id, line.cut_left(d), "Storage", level, s);
        line.cut_left(gap);
    }
    let mut bars = line.inset(0.0, 4.0);
    let third = bars.h / 3.0;
    for (id, level) in [("p1", Level::Share(0.4)), ("p2", Level::Span { from: NOW - 3000, until: NOW + 1000 }), ("p3", Level::Busy)] {
        ui.progress(id, bars.cut_top(third), "Copying", level);
    }

    let (one, two) = (ui.row_height(false), ui.row_height(true));
    let (sw, _) = ui.switch_size();
    let mut card = ui.section(&mut r, "Recording", one + 2.0 * two);
    let end = Row { end: sw + 4.0, ..Default::default() };
    ui.row("s1", card.cut_top(two), Row { title: "Instant replay", detail: "Keeps the last 30 seconds", ..end }, None, |ui, r| ui.switch("replay", inset_end(r), "Instant replay", true, false, Do(0)));
    ui.row("s2", card.cut_top(two), Row { title: "Microphone", detail: "Default device", ..end }, None, |ui, r| ui.switch("mic", inset_end(r), "Microphone", false, false, Do(0)));
    ui.row("s3", card.cut_top(one), Row { title: "Webcam", disabled: true, ..end }, None, |ui, r| ui.switch("cam", inset_end(r), "Webcam", true, true, Do(0)));

    ui.heading(&mut r, "Library");
    let rows = [("Harbour", "3840 × 2400", "picture", "now", true), ("Walkthrough of the new layout with a long name", "2 minutes", "video", "4:00 PM", false)];
    for (i, (title, detail, g, meta, chosen)) in rows.into_iter().enumerate() {
        ui.row(format!("l{i}").as_str(), r.cut_top(two), Row { title, detail, glyph: Some(g.into()), meta, chosen, ..Default::default() }, Some(Do(i)), |_, _| {});
        r.cut_top(2.0);
    }
    r.cut_top(gap);
    for (tone, s) in [
        (Tone::Neutral, "Saved to Pictures."),
        (Tone::Good, "All 12 files were sent."),
        (Tone::Warning, "Less than 2 GB is free. Recording stops when the disk is full, and what was recorded so far is kept."),
        (Tone::Bad, "The microphone is in use by another program."),
    ] {
        ui.note(&mut r, tone, s);
        r.cut_top(t.space(Space::Tight));
    }
    ui.paragraph(&mut r, "A paragraph goes on for as many lines as it needs, and what comes next starts below its last one.", Type::Body, Ink::Dim);
    r.cut_top(gap);
    let mut line = r.cut_top(h);
    for (f, i) in [(Fill::Card, Ink::Text), (Fill::Track, Ink::Text), (Fill::Well, Ink::Dim), (Fill::Raised, Ink::OnRaised), (Fill::Accent, Ink::OnAccent), (Fill::Danger, Ink::OnDanger)] {
        let c = line.cut_left((r.w - 40.0) / 6.0);
        line.cut_left(8.0);
        ui.surface(c, Corner::Inner, f);
        ui.text_as(c, "Aa", Type::Strong, i, mantel_kit::compose::Align::Center);
    }
}
fn inset_end(r: Rect) -> Rect {
    rect(r.x, r.y, r.w - 4.0, r.h)
}
fn ui_size(t: &Tokens) -> (f32, f32) {
    let k = t.text_scale - 1.0;
    (1000.0 * (1.0 + k * 0.62), 760.0 * (1.0 + k * 0.72))
}

fn glyphs(ui: &mut Ui<Do>) {
    let a = rect(0.0, 0.0, 900.0, 560.0).inset(20.0, 20.0);
    let cell = (a.w / 10.0, a.h / (NAMES.len() as f32 / 10.0).ceil());
    for (i, (name, _)) in NAMES.iter().enumerate() {
        let mut r = rect(a.x + (i % 10) as f32 * cell.0, a.y + (i / 10) as f32 * cell.1, cell.0, cell.1);
        let g = r.cut_top(28.0);
        ui.glyph(g, Glyph::named(name), Ink::Text, "");
        ui.text_as(r.cut_top(18.0), name, Type::Caption, Ink::Dim, mantel_kit::compose::Align::Center);
    }
}

/// Soft colours, as a blurred wallpaper has them.
fn wall(p: &mut Painter, dark: bool) {
    let c = |d: u32, l: u32| rgb(if dark { d } else { l });
    p.fill_gradient(p.area(), 0.0, &[(0.0, c(0x4a3ac0, 0xffc9a8)), (0.5, c(0x7a2f9a, 0xe0c8f0)), (1.0, c(0xd0705a, 0xb8d0ff))], true);
    p.fill_gradient(p.area(), 0.0, &[(0.0, Color::BLACK.alpha(0.0)), (1.0, c(0x1a5ac8, 0xc8e4ee).alpha(0.7))], false);
}

fn save(gfx: &Gfx, t: &Tokens, st: &mut State, size: (f32, f32), scale: f32, to: &Path, view: &mut dyn FnMut(&mut Ui<Do>)) -> Result<()> {
    let dark = t.palette.dark;
    let (px, _) = offscreen::picture(gfx, t, st, size, scale, NOW, &|p| wall(p, dark), view)?;
    let (w, h) = ((size.0 * scale).ceil() as u32, (size.1 * scale).ceil() as u32);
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
        let mut format = GUID_WICPixelFormat32bppBGRA;
        frame.SetPixelFormat(&mut format)?;
        frame.WritePixels(h, w * 4, &px)?;
        frame.Commit()?;
        e.Commit()
    }
}
