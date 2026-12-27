//! The program as Core would meet it, and pictures of the window. The servers are on this computer and nobody answers there, so
//! nothing leaves it.

use mantel_check::{check, Options};
use mantel_kit::compose::Gfx;
use mantel_kit::shapes::color::rgb;
use mantel_kit::window::title_area;
use mantel_kit::{offscreen, system, Line, State, Tokens};
use mantel_protocol::json;
use mantel_send::post::{Done, Face, Going, Phase, Which};
use mantel_send::window::{size, Form};

#[test]
fn the_checker_of_mantel_is_content() {
    let folder = std::env::temp_dir().join(format!("mantel-send-check-{}", std::process::id()));
    let to = folder.join("modules").join("send");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_mantel-send"), to.join("mantel-send.exe")).unwrap();
    // The usual servers are public ones. Here nothing may go to them, whatever is asked.
    let manifest = mantel_send::module::MANIFEST.replace("ws://relay.magic-wormhole.io:4000/v1", "ws://127.0.0.1:9/v1").replace("transit.magic-wormhole.io:4001", "127.0.0.1:9");
    assert!(!manifest.contains("magic-wormhole"));
    std::fs::write(to.join("module.json"), manifest).unwrap();
    // Only what opens no window, leaves the clipboard alone and talks to nobody.
    let calls = vec![
        ("receive".into(), json!({ "code": "hello" })),
        ("send".into(), json!({ "paths": ["not a whole path"] })),
        ("accept".into(), json!({})),
        ("refuse".into(), json!({})),
        ("cancel".into(), json!({ "what": "send" })),
        ("copy_code".into(), json!({})),
        ("show".into(), json!({ "id": 1 })),
        ("hide".into(), json!({ "id": 1 })),
    ];
    let r = check(&to, &Options { calls, ..Options::default() });
    for _ in 0..50 {
        if std::fs::remove_dir_all(&folder).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    println!("skipped: {:?}", r.skipped);
    // It says no where there is nothing to do, and that is all there is to complain about.
    let said: Vec<&str> = r.faults.iter().map(|f| f.text.as_str()).collect();
    let no = |command: &str, code: &str| format!("{command} failed with the code {code}");
    assert!(r.passed(), "{said:#?}");
    assert_eq!(said, [no("receive", "bad_input"), no("send", "bad_input"), no("accept", "nothing"), no("refuse", "nothing"), no("copy_code", "nothing"), no("show", "gone")]);
}

/// Everything has its place, in every state and with large text.
#[test]
fn the_window_holds_what_is_in_it() {
    let _drawing = system::prepare_thread().unwrap();
    let gfx = Gfx::new().unwrap();
    let going = |phase| Going { name: "A very long name of a folder that nobody would want to read to its end".into(), bytes: 3_400_000, files: Some(12), phase };
    let out = |p| Face { out: Some(going(p)), ..Face::default() };
    let inn = |p| Face { inn: Some(going(p)), ..Face::default() };
    let done = |sent, result| Face { done: vec![Done { id: 1, sent, name: "harbour.jpg".into(), bytes: 3_400_000, result }], ..Face::default() };
    let failed = "The other side entered a wrong code. Send it again with a new one.";
    let states = [
        ("send", Which::Send, Face::default(), vec!["page", "files", "folder"]),
        ("sent", Which::Send, done(true, Err(failed.into())), vec!["files", "folder"]),
        ("waiting", Which::Send, out(Phase::Waiting("4711-tobacco-informant".into())), vec!["copy", "cancel"]),
        ("sending", Which::Send, out(Phase::Moving(1_200_000, 3_400_000)), vec!["level", "cancel"]),
        ("receive", Which::Receive, Face::default(), vec!["code", "receive"]),
        ("looking", Which::Receive, Face { inn: Some(Going { name: String::new(), bytes: 0, files: None, phase: Phase::Starting }), ..Face::default() }, vec!["level", "cancel"]),
        ("asked", Which::Receive, inn(Phase::Asking), vec!["yes", "no"]),
        ("saved", Which::Receive, done(false, Ok(Some("C:/made up".into()))), vec!["code", "last", "show"]),
    ];
    for scale in [1.0f32, 2.0] {
        let t = Tokens::new(true, rgb(0x8b7cff)).with_text_scale(scale);
        for (name, page, face, spots) in &states {
            let mut form = Form::new(*page);
            form.code = Line::new("7-guitarist-revenge");
            form.wrong = (*name == "receive").then(|| "This is not a code.".into());
            let s = size(scale);
            let record = offscreen::record(&gfx, &t, &mut State::default(), 0, &mut |ui| {
                let area = title_area(ui, s, "Send Files", &Default::default(), false, false);
                form.view(ui, face, area)
            })
            .unwrap();
            let place = |id: &str| record.spot((*id).into()).unwrap_or_else(|| panic!("{name}: {id} is missing")).area;
            for spot in spots {
                let a = place(spot);
                assert!(a.x >= 0.0 && a.y >= 0.0 && a.x + a.w <= s.0 && a.y + a.h <= s.1, "{name} at {scale}: {spot} is cut off");
            }
            // What stands above the buttons does not reach into them.
            if let Some(b) = ["cancel", "yes", "files"].iter().find(|b| spots.contains(b)) {
                let top = place(b).y;
                let low = record.spots.iter().filter(|s| s.area.y < top).map(|s| s.area.y + s.area.h).filter(|y| *y < s.1 - 1.0).fold(0.0, f32::max);
                assert!(low <= top + 0.5 || *b == "files", "{name} at {scale}: {low} reaches into {top}");
            }
        }
    }
}
