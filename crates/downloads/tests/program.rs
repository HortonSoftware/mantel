//! The program as Core would meet it, with a scratch folder, and with another name that it writes down only where the Chrome of a person
//! does not look. With that name it does not look for the real Steam either. `setup` is not called because it shows a window.
use mantel_browser::lab::forget;
use mantel_check::{check, Options};
use mantel_downloads::module::MANIFEST;
use mantel_downloads::HOST;
use mantel_protocol::json;

#[test]
fn the_checker_of_mantel_is_content() {
    std::env::set_var("MANTEL_BROWSER_HOST", format!("test.mantel.check{}", std::process::id()));
    let folder = std::env::temp_dir().join(format!("mantel-downloads-check-{}", std::process::id()));
    let to = folder.join("modules").join("downloads");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_mantel-downloads"), to.join("mantel-downloads.exe")).unwrap();
    std::fs::write(to.join("module.json"), MANIFEST).unwrap();
    // There is no such download, so it fails, which is an answer like any other.
    let calls = ["open", "show", "pause", "resume", "cancel", "hide"].map(|c| (c.to_string(), json!({ "id": 1 })));
    let r = check(&to, &Options { calls: calls.into(), ..Options::default() });
    // Some of the conversations end with the program being ended.
    forget(&HOST);
    for _ in 0..50 {
        if std::fs::remove_dir_all(&folder).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(r.passed(), "{:#?}", r.faults);
}
