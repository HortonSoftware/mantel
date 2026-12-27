//! The program as Core would meet it, with a scratch folder. Nothing is called that opens a window or changes the clipboard.
use mantel_check::{check, Options};
use mantel_protocol::json;

#[test]
fn the_checker_of_mantel_is_content() {
    let folder = std::env::temp_dir().join(format!("mantel-library-check-{}", std::process::id()));
    let to = folder.join("modules").join("library");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_mantel-library"), to.join("mantel-library.exe")).unwrap();
    std::fs::write(to.join("module.json"), include_str!("../module.json")).unwrap();
    let calls = vec![("find".into(), json!({ "query": "yesterday" }))];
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
