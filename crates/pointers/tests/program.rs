//! The program as Core would meet it, with a scratch folder. `MANTEL_TEST` keeps it from the pointers of the person and from hearing
//! anything. Nothing is called that opens a window.
use mantel_check::{check, Options};
use mantel_pointers::module::MANIFEST;
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn the_checker_of_mantel_is_content() {
    // Handed down to every program that is started from here.
    std::env::set_var("MANTEL_TEST", "1");
    let folder = std::env::temp_dir().join(format!("mantel-pointers-check-{}", std::process::id()));
    let to = folder.join("modules").join("pointers");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_mantel-pointers"), to.join("mantel-pointers.exe")).unwrap();
    std::fs::write(to.join("module.json"), MANIFEST).unwrap();
    let r = check(&to, &Options::default());
    for _ in 0..50 {
        if std::fs::remove_dir_all(&folder).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(r.passed(), "{:#?}", r.faults);
}

/// The helper puts the pointers back if whoever started it dies, which closes its input. Here it only says so.
#[test]
fn the_helper_puts_them_back_when_its_program_dies() {
    let helped = |last: &[u8]| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_mantel-pointers"));
        let mut c = c.arg("--mind").env("MANTEL_TEST", "1").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut input = c.stdin.take().unwrap();
        input.write_all(last).unwrap();
        drop(input);
        String::from_utf8(c.wait_with_output().unwrap().stdout).unwrap().trim().to_string()
    };
    assert_eq!(helped(b""), "put back");
    assert_eq!(helped(b"."), "");
}
