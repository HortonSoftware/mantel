//! The program as Core would meet it, with a scratch folder. `MANTEL_TEST` gives it a computer without windows, in which nothing starts.
//! Nothing is called that opens a window.
use mantel_check::{check, Options};
use mantel_protocol::json;
use mantel_workspaces::module::MANIFEST;

#[test]
fn the_checker_is_content_with_the_workspaces() {
    // Handed down to every program that is started from here.
    std::env::set_var("MANTEL_TEST", "1");
    let folder = std::env::temp_dir().join(format!("mantel-workspaces-check-{}", std::process::id()));
    let to = folder.join("modules").join("workspaces");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_mantel-workspaces"), to.join("mantel-workspaces.exe")).unwrap();
    std::fs::write(to.join("module.json"), MANIFEST).unwrap();
    let calls = [
        ("save", json!({ "name": "Work" })),
        ("list", json!({})),
        ("open", json!({ "id": 1 })),
        ("open.key", json!({ "key": 1 })),
        ("stop", json!({})),
        ("find", json!({ "query": "work", "limit": 5 })),
    ];
    let r = check(&to, &Options { calls: calls.map(|(n, i)| (n.to_string(), i)).to_vec(), ..Options::default() });
    for _ in 0..50 {
        if std::fs::remove_dir_all(&folder).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    println!("skipped: {:?}", r.skipped);
    assert!(r.passed(), "{:#?}", r.faults);
}
