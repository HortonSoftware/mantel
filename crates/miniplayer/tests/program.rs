//! The program as Core would meet it, with a scratch folder and another name, which it writes down only where the Chrome of a person does
//! not look. `open` is not called because it shows a window.
use mantel_browser::lab::forget;
use mantel_check::{check, Options};
use mantel_miniplayer::module::MANIFEST;
use mantel_miniplayer::HOST;

#[test]
fn the_checker_of_mantel_is_content() {
    std::env::set_var("MANTEL_BROWSER_HOST", format!("test.mantel.check{}", std::process::id()));
    let folder = std::env::temp_dir().join(format!("mantel-miniplayer-check-{}", std::process::id()));
    let to = folder.join("modules").join("miniplayer");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_mantel-miniplayer"), to.join("mantel-miniplayer.exe")).unwrap();
    std::fs::write(to.join("module.json"), MANIFEST).unwrap();
    // There is no browser, so it fails, which is an answer like any other.
    let r = check(&to, &Options { calls: vec![("toggle".into(), mantel_protocol::json!({}))], ..Options::default() });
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
