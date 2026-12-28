//! The program as Core would meet it, with a scratch folder. Nothing is called that opens a window, records or changes the clipboard.
use mantel_check::{check, Options};
use mantel_protocol::{json, Value};

#[test]
fn the_checker_of_mantel_is_content() {
    let folder = std::env::temp_dir().join(format!("mantel-recording-check-{}", std::process::id()));
    let to = folder.join("modules").join("recording");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_mantel-recording"), to.join("mantel-recording.exe")).unwrap();
    let mut manifest: Value = serde_json::from_str(include_str!("../module.json")).unwrap();
    // The checker changes every setting it finds. Some of them would have it keep the real screen, and listen to the real microphone.
    manifest["settings"].as_array_mut().unwrap().retain(|s| s["key"] == "source" || s["key"] == "replay_seconds");
    std::fs::write(to.join("module.json"), manifest.to_string()).unwrap();
    let calls = vec![
        ("files.list".into(), json!({ "limit": 10 })),
        ("files.list".into(), json!({ "limit": 10, "before": 7 })),
        ("stop".into(), json!({})),
        ("replay.save".into(), json!({})),
        ("delete".into(), json!({ "id": 1 })),
        // Background recording is off, and there is no footage.
        ("background.pause".into(), json!({})),
        ("mark".into(), json!({})),
        ("timeline".into(), json!({})),
        ("footage.delete".into(), json!({})),
        // Nobody keeps settings here, and it has to say so.
        ("sound".into(), json!({ "value": false })),
        // A tool may not send anything to the phone, and hears that before anybody looks for the file.
        ("to_phone".into(), json!({ "id": 1 })),
    ];
    let r = check(&to, &Options { calls, ..Options::default() });
    for _ in 0..50 {
        if std::fs::remove_dir_all(&folder).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    println!("skipped: {:?}", r.skipped);
    // What there is nothing to do for fails, and says so. Nothing else is wrong.
    let failed: Vec<_> = r.faults.iter().filter(|f| f.name == "call").filter_map(|f| f.text.split(' ').next()).collect();
    assert!(r.passed() && r.faults.len() == 7, "{:#?}", r.faults);
    assert_eq!(failed, ["files.list", "stop", "replay.save", "delete", "background.pause", "mark", "timeline"]);
}
