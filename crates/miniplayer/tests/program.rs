//! The program as Core would meet it, with a scratch folder and another name for browsers. Nothing is written into the registry: that
//! begins with `open`, which is not called because it shows a window.
use mantel_check::{check, Options};
use mantel_miniplayer::module::MANIFEST;

#[test]
fn the_checker_of_mantel_is_content() {
    std::env::set_var("MANTEL_MINI_HOST", format!("test.mantel.check{}", std::process::id()));
    let folder = std::env::temp_dir().join(format!("mantel-miniplayer-check-{}", std::process::id()));
    let to = folder.join("modules").join("miniplayer");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_mantel-miniplayer"), to.join("mantel-miniplayer.exe")).unwrap();
    std::fs::write(to.join("module.json"), MANIFEST).unwrap();
    // There is no browser, so it fails, which is an answer like any other.
    let r = check(&to, &Options { calls: vec![("toggle".into(), mantel_protocol::json!({}))], ..Options::default() });
    for _ in 0..50 {
        if std::fs::remove_dir_all(&folder).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(r.passed(), "{:#?}", r.faults);
}
