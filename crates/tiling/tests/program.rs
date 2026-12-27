//! The program as Core would meet it, with a scratch folder. `MANTEL_TEST` gives it a made-up desktop without windows.
use mantel_check::{check, Options};
use mantel_protocol::json;
use mantel_tiling::module::MANIFEST;

#[test]
fn the_checker_of_mantel_is_content() {
    // Handed down to every program that is started from here.
    std::env::set_var("MANTEL_TEST", "1");
    let folder = std::env::temp_dir().join(format!("mantel-tiling-check-{}", std::process::id()));
    let to = folder.join("modules").join("tiling");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_mantel-tiling"), to.join("mantel-tiling.exe")).unwrap();
    std::fs::write(to.join("module.json"), MANIFEST).unwrap();
    let calls = vec![
        ("toggle".into(), json!({ "screen": "DISPLAY1", "value": true })),
        ("layout".into(), json!({ "screen": "DISPLAY1", "value": "middle" })),
        ("focus".into(), json!({ "to": "left" })),
        ("swap".into(), json!({ "to": "up" })),
        ("main".into(), json!({})),
        ("stack".into(), json!({})),
        ("size".into(), json!({ "to": "wider" })),
        ("even".into(), json!({ "screen": "DISPLAY1" })),
        ("hold".into(), json!({ "seconds": 1 })),
        ("release".into(), json!({ "id": 1 })),
        ("state".into(), json!({})),
        ("set".into(), json!({ "screen": "DISPLAY2", "on": true, "windows": [] })),
        // Nothing is there that could float, which is an answer like any other.
        ("float".into(), json!({ "value": "yes" })),
        ("float".into(), json!({ "value": "no", "window": 7 })),
    ];
    let r = check(&to, &Options { calls, ..Options::default() });
    for _ in 0..50 {
        if std::fs::remove_dir_all(&folder).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    println!("skipped: {:?}", r.skipped);
    assert!(r.passed(), "{:#?}", r.faults);
}
