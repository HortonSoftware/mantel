//! The program as Core would meet it, with a scratch folder. Nothing is called that opens a window or changes the clipboard.
use mantel_check::{check, Options};
use mantel_protocol::json;

#[test]
fn the_checker_of_mantel_is_content() {
    let folder = std::env::temp_dir().join(format!("mantel-capture-check-{}", std::process::id()));
    let to = folder.join("modules").join("capture");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_mantel-capture"), to.join("mantel-capture.exe")).unwrap();
    std::fs::write(to.join("module.json"), include_str!("../module.json")).unwrap();
    // A tool may not send anything to the phone. If it could, the one that is not there would be a fault.
    let calls = vec![("files.list".into(), json!({ "limit": 5 })), ("to_phone".into(), json!({ "id": 1 }))];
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
