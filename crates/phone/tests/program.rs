//! The program as Core would meet it, what the bar gets, and pictures of the window. No phone is paired, so nothing leaves the
//! computer.

use mantel_check::{check, Options};
use mantel_kit::compose::Gfx;
use mantel_kit::shapes::color::rgb;
use mantel_kit::shapes::rect;
use mantel_kit::{offscreen, system, Line, State, Tokens};
use mantel_phone::engine::Engine;
use mantel_phone::keep::Paired;
use mantel_phone::pair::No;
use mantel_phone::talk::Say;
use mantel_phone::window::{size, Form, Step};
use mantel_phone::{module, show, tls};
use mantel_protocol::item::{self, Item, Show};
use mantel_protocol::{json, Manifest};
use std::path::{Path, PathBuf};

fn folder(name: &str) -> PathBuf {
    let f = std::env::temp_dir().join(format!("mantel-phone-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&f).unwrap();
    f
}

#[test]
fn the_checker_of_mantel_is_content() {
    let folder = folder("check");
    let to = folder.join("modules").join("phone");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_mantel-phone"), to.join("mantel-phone.exe")).unwrap();
    std::fs::write(to.join("module.json"), module::MANIFEST).unwrap();
    // Not `pair`, which opens the window.
    let calls = vec![("forget".into(), json!({})), ("hide".into(), json!({ "id": "a" })), ("stop_test".into(), json!({})), ("record".into(), json!({ "hours": 1 }))];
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

#[test]
fn the_items_fit_the_manifest_and_the_line() {
    let (manifest, found) = Manifest::read(module::MANIFEST).unwrap();
    assert!(found.is_empty(), "{found:?}");
    let folder = folder("items");
    let engine = Engine::open(folder.clone(), "PC".into()).unwrap();
    let fits = |now: u64| {
        engine.with(|s| {
            let all = show::items(s, now);
            let found = item::check(&all, &manifest);
            assert!(found.is_empty(), "{found:?}");
            all
        })
    };
    assert!(serde_json::to_string(&fits(0)).unwrap().contains("\"Pair\""));
    engine.change(|s| s.kept.phone = Some(Paired { print: "00".repeat(32), name: " ".into(), addresses: vec![] }));
    for trouble in [None, Some(tls::Fail::Refused), Some(tls::Fail::Stranger)] {
        engine.change(|s| (s.trouble, s.last) = (trouble, Some(1_790_000_000_000)));
        assert!(serde_json::to_string(&fits(0)).unwrap().contains("Last seen "));
    }

    // More than fits, in letters that take the most room.
    let long = "\u{1F6A2}".repeat(1000);
    let notices: Vec<_> = (0..300u64)
        .map(|i| {
            let package = if i < 5 { "com.google.android.gm" } else { "example.mail" };
            json!({ "id": format!("{i:024}"), "app": "Mail", "package": package, "title": long[..800], "text": long, "time": 1_790_000_000_000 - i, "stamp": 1, "dismissable": true })
        })
        .collect();
    let at = Default::default();
    engine.change(|s| {
        s.desk.hear(serde_json::from_value(json!({ "kind": "hello", "version": 1, "name": "Phone", "access": false, "unrestricted": false })).unwrap(), at);
        s.desk.hear(serde_json::from_value(json!({ "kind": "all", "notices": notices })).unwrap(), at);
        let quiet = json!({ "id": "q", "app": "", "package": "example.shop", "title": "", "time": 1_790_000_000_001u64, "stamp": 1, "dismissable": true, "quiet": true });
        s.desk.hear(Say::Posted { n: 1, notice: serde_json::from_value(quiet).unwrap() }, at);
        let loud = json!({ "id": "l", "app": "Mail", "package": "example.mail", "title": "Boat", "time": 1_790_000_000_002u64, "stamp": 1, "dismissable": true });
        s.desk.hear(Say::Posted { n: 2, notice: serde_json::from_value(loud).unwrap() }, at);
        s.desk.start_test(at);
    });
    let all = fits(1);
    let shows = |id: &str| if let Some(Item::Notice(n)) = all.get(id) { Some((n.show, n.title.clone())) } else { None };
    assert_eq!(shows("n-l"), Some((Show::Card, "Boat".into())));
    assert_eq!(shows("n-q"), Some((Show::History, "Phone".into())));
    let gmail = format!("n-{:024}", 0);
    assert_eq!(shows(&gmail).unwrap().0, Show::History);
    assert!(serde_json::to_string(&all).unwrap().contains("Test until "));
    engine.no_gmail(true);
    assert!(!fits(1).contains_key(&gmail));
    std::fs::remove_dir_all(folder).unwrap();
}

/// Everything has its place, in every state and with large text. With MANTEL_PICTURES the pictures are kept there.
#[test]
fn the_window_holds_what_is_in_it() {
    let _drawing = system::prepare_thread().unwrap();
    let gfx = Gfx::new().unwrap();
    let states: [(&str, &str, Step, &[&str]); 5] = [
        ("empty", "", Step::Writing, &["address", "go"]),
        ("looking", "192.0.2.7", Step::Looking, &["address", "go"]),
        ("wrong", "192.0.2.7", Step::Wrong(No::Away.text()), &["address", "go"]),
        ("compare", "192.0.2.7", Step::Compare("048213".into()), &["same", "different"]),
        ("said", "192.0.2.7", Step::Said("048213".into()), &["different"]),
    ];
    for (dark, scale) in [(true, 1.0f32), (false, 1.0), (true, 2.0)] {
        let mut t = Tokens::new(dark, rgb(0x8b7cff));
        t.text_scale = scale;
        for (name, address, step, spots) in &states {
            let form = Form { address: Line::new(address), step: step.clone() };
            let (w, h) = size(scale);
            let area = rect(0.0, 0.0, w, h);
            let back = if dark { rgb(0x202024) } else { rgb(0xf4f4f6) };
            let (px, record) = offscreen::picture(&gfx, &t, &mut State::default(), (w, h), 1.0, 0, &|p| p.fill(area, 0.0, back), &mut |ui| form.view(ui, area)).unwrap();
            for spot in *spots {
                let a = record.spot((*spot).into()).unwrap_or_else(|| panic!("{name}: {spot} is missing")).area;
                assert!(a.x >= 0.0 && a.y >= 0.0 && a.x + a.w <= w && a.y + a.h <= h, "{name}: {spot} is cut off");
            }
            if let Some(to) = std::env::var_os("MANTEL_PICTURES") {
                bitmap(&Path::new(&to).join(format!("phone-{name}-{}-{scale}.bmp", if dark { "dark" } else { "light" })), w.ceil() as i32, h.ceil() as i32, &px);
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
