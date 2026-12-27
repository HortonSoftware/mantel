//! The program as Core would meet it, and pictures of the window. Nobody is signed in, so nothing leaves the computer.

use mantel_check::{check, Options};
use mantel_google::window::{size, Form, Status};
use mantel_kit::compose::Gfx;
use mantel_kit::shapes::color::rgb;
use mantel_kit::shapes::rect;
use mantel_kit::{offscreen, system, Line, State, Tokens};
use mantel_protocol::json;
use std::path::Path;

#[test]
fn the_checker_of_mantel_is_content() {
    let folder = std::env::temp_dir().join(format!("mantel-google-check-{}", std::process::id()));
    let to = folder.join("modules").join("google");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_mantel-google"), to.join("mantel-google.exe")).unwrap();
    std::fs::write(to.join("module.json"), mantel_google::module::MANIFEST).unwrap();
    // Only what opens neither the window nor the browser.
    let calls =
        vec![("set_client".into(), json!({ "id": "1-made-up.apps.googleusercontent.com", "secret": "made-up" })), ("cancel_sign_in".into(), json!({})), ("sign_out".into(), json!({ "client": true }))];
    let r = check(&to, &Options { calls, ..Options::default() });
    for _ in 0..50 {
        if std::fs::remove_dir_all(&folder).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    println!("skipped: {:?}", r.skipped);
    assert!(r.passed() && r.faults.is_empty(), "{:#?}", r.faults);
}

/// Everything has its place, in every state and with large text. With MANTEL_PICTURES the pictures are kept there.
#[test]
fn the_window_holds_what_is_in_it() {
    let _drawing = system::prepare_thread().unwrap();
    let gfx = Gfx::new().unwrap();
    let id = "123456789012-madeupmadeupmadeupmadeupmade.apps.googleusercontent.com";
    let why = "Google does not know this client ID and secret.";
    let states =
        [("empty", "", "", Status::Writing), ("filled", id, "made-up-secret", Status::Writing), ("away", id, "made-up-secret", Status::Away), ("wrong", id, "made-up-secret", Status::Wrong(why))];
    for (dark, scale) in [(true, 1.0f32), (false, 1.0), (true, 2.0)] {
        let mut t = Tokens::new(dark, rgb(0x8b7cff));
        t.text_scale = scale;
        for (name, id, secret, status) in &states {
            let form = Form { id: Line::new(id), secret: Line::new(secret), status: *status };
            let (w, h) = size(scale);
            let area = rect(0.0, 0.0, w, h);
            let (px, record) =
                offscreen::picture(&gfx, &t, &mut State::default(), (w, h), 1.0, 0, &|p| p.fill(area, 0.0, if dark { rgb(0x202024) } else { rgb(0xf4f4f6) }), &mut |ui| form.view(ui, area)).unwrap();
            for spot in ["id", "secret", "go", "page"] {
                let a = record.spot(spot.into()).unwrap_or_else(|| panic!("{name}: {spot} is missing")).area;
                assert!(a.x >= 0.0 && a.y >= 0.0 && a.x + a.w <= w && a.y + a.h <= h, "{name}: {spot} is cut off");
            }
            if let Some(to) = std::env::var_os("MANTEL_PICTURES") {
                bitmap(&Path::new(&to).join(format!("google-{name}-{}-{scale}.bmp", if dark { "dark" } else { "light" })), w.ceil() as i32, h.ceil() as i32, &px);
            }
        }
    }
}

fn bitmap(to: &Path, w: i32, h: i32, px: &[u8]) {
    let mut out = b"BM".to_vec();
    out.extend((54 + px.len() as u32).to_le_bytes());
    out.extend([0; 4]);
    out.extend(54u32.to_le_bytes());
    out.extend(40u32.to_le_bytes());
    // A negative height: the first line is the top.
    out.extend(w.to_le_bytes());
    out.extend((-h).to_le_bytes());
    out.extend([1, 0, 32, 0]);
    out.extend([0; 24]);
    out.extend(px);
    std::fs::write(to, out).unwrap();
}
