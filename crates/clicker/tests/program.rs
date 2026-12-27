//! The program as Core would meet it, with a scratch folder. `MANTEL_TEST` keeps its output from the real mouse and has it listen to
//! neither the keyboard nor the mouse. Nothing is called that opens a window.
use mantel_check::{check, Options};
use mantel_clicker::module::MANIFEST;
use mantel_protocol::json;
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn the_checker_of_mantel_is_content() {
    // Handed down to every program that is started from here.
    std::env::set_var("MANTEL_TEST", "1");
    let folder = std::env::temp_dir().join(format!("mantel-clicker-check-{}", std::process::id()));
    let to = folder.join("modules").join("clicker");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_mantel-clicker"), to.join("mantel-clicker.exe")).unwrap();
    std::fs::write(to.join("module.json"), MANIFEST).unwrap();
    let calls = vec![
        ("button".into(), json!({ "value": "right" })),
        ("kind".into(), json!({ "value": "hold" })),
        ("preset.save".into(), json!({ "name": "Boat" })),
        ("preset.list".into(), json!({})),
        ("preset.use".into(), json!({ "id": 1 })),
        ("preset.delete".into(), json!({ "id": 2 })),
        ("start".into(), json!({ "preset": 1 })),
        ("stop".into(), json!({})),
        // The checker is a tool and not the person.
        ("toggle".into(), json!({})),
    ];
    let r = check(&to, &Options { calls, ..Options::default() });
    for _ in 0..50 {
        if std::fs::remove_dir_all(&folder).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    println!("skipped: {:?}", r.skipped);
    // `toggle` is refused, which is an answer like any other. That it is, is tested in `module`.
    assert!(r.passed(), "{:#?}", r.faults);
}

/// The helper lets go if whoever started it dies, which closes its input. Here it only says what it would do.
#[test]
fn the_helper_lets_go_when_its_program_dies() {
    let helped = |last: &[u8]| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_mantel-clicker"));
        let mut c = c.args(["--mind", "right"]).env("MANTEL_TEST", "1").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut input = c.stdin.take().unwrap();
        input.write_all(last).unwrap();
        drop(input);
        String::from_utf8(c.wait_with_output().unwrap().stdout).unwrap().trim().to_string()
    };
    assert_eq!(helped(b""), "let go of right");
    assert_eq!(helped(b"."), "");
}
