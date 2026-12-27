//! The program as Core would meet it, with a scratch folder. With `MANTEL_TEST` it listens to neither the mouse nor the keyboard and
//! shows nothing.
use mantel_check::{check, Options};
use mantel_menu::module::MANIFEST;
use mantel_protocol::json;

#[test]
fn the_checker_of_mantel_is_content() {
    // Handed down to every program that is started from here.
    std::env::set_var("MANTEL_TEST", "1");
    let folder = std::env::temp_dir().join(format!("mantel-menu-check-{}", std::process::id()));
    let to = folder.join("modules").join("menu");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_mantel-menu"), to.join("mantel-menu.exe")).unwrap();
    std::fs::write(to.join("module.json"), MANIFEST).unwrap();
    let calls = vec![("show".into(), json!({ "folder": folder.to_string_lossy(), "x": 10, "y": 10 }))];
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
