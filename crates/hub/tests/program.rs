//! The program itself, with a folder and a pipe of its own, and without modules that run.

use mantel_protocol::pipe::{connect, PipeName};
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

struct Scratch {
    home: PathBuf,
    pipe: PipeName,
    core: Option<Child>,
}

impl Scratch {
    fn new(what: &str) -> Scratch {
        let home = std::env::temp_dir().join(format!("mantel-program-{what}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        Scratch { home, pipe: PipeName::for_test(what), core: None }
    }
    fn command(&self) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_mantel-core"));
        c.env("MANTEL_TEST", "1").env("MANTEL_HOME", &self.home).env("MANTEL_PIPE", self.pipe.as_str()).stdin(Stdio::null());
        c
    }
    fn begin(&mut self) {
        self.core = Some(self.command().stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
        let until = Instant::now() + Duration::from_secs(10);
        while connect(&self.pipe, Duration::from_secs(1)).is_err() {
            assert!(Instant::now() < until, "Core does not listen");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    fn ask(&self, words: &[&str]) -> (i32, String, String) {
        let Output { status, stdout, stderr } = self.command().args(words).output().unwrap();
        (status.code().unwrap(), String::from_utf8(stdout).unwrap(), String::from_utf8(stderr).unwrap())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Some(mut c) = self.core.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

#[test]
fn program_answers_and_quits() {
    let mut s = Scratch::new("answers");
    assert_eq!(s.ask(&["status"]), (3, String::new(), "Core does not run.\n".into()));
    s.begin();
    let (code, out, _) = s.ask(&["status"]);
    assert_eq!((code, out.as_str()), (0, "Core 0.1.0, protocol 1.2\n"));
    assert_eq!(s.ask(&["busy"]), (0, String::new(), String::new()));
    // Installed while Core runs, and not usable.
    let folder = s.home.join("modules").join("Copy of demo");
    std::fs::create_dir_all(&folder).unwrap();
    let demo = r#"{"id":"demo","name":"Demo","version":"1.0.0","protocol":{"major":1,"minor":0},"program":"demo.exe","data_version":1}"#;
    std::fs::write(folder.join("module.json"), demo).unwrap();
    let (code, out, _) = s.ask(&["call", "core/modules.scan"]);
    assert_eq!(code, 0);
    assert!(out.contains("Copy of demo") && out.contains("\"held\"") && out.contains("its folder has to be called demo"), "{out}");
    assert_eq!(s.ask(&["status"]).0, 1);

    assert_eq!(s.ask(&["start", "nobody"]).0, 1);
    assert_eq!(s.ask(&["start", "../demo"]).0, 1);
    assert_eq!(s.ask(&["call", "core/settings.set", "{"]).0, 2);
    assert_eq!(s.ask(&["call", "core/dance"]), (1, String::new(), "Failed (unknown_command): Core has no such command.\n".into()));
    assert_eq!(s.ask(&["dance"]).0, 2);
    assert_eq!(s.ask(&["quit"]), (0, String::new(), String::new()));
    assert!(s.core.take().unwrap().wait().unwrap().success());
    assert_eq!(s.ask(&["status"]).0, 3);
}

#[test]
fn program_runs_once() {
    let mut s = Scratch::new("once");
    s.begin();
    assert_eq!(s.ask(&[]), (1, String::new(), "Core runs already.\n".into()));
    // Another pipe does not help: the folder is taken too.
    let out = s.command().env("MANTEL_PIPE", PipeName::for_test("second").as_str()).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    // Nor does another folder.
    let out = s.command().env("MANTEL_HOME", s.home.join("other")).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
}

/// Without this line Windows would open a console window when Core is started from the bar or at sign-in.
#[test]
fn program_opens_no_console_of_its_own() {
    let bytes = std::fs::read(env!("CARGO_BIN_EXE_mantel-core")).unwrap();
    let line = b"WindowsSettings\">detached</consoleAllocationPolicy>";
    assert!(bytes.windows(line.len()).any(|w| w == line));
}

/// As it is installed: nothing says where the data folder is, and the modules lie beside the program.
#[test]
fn modules_beside_the_program_are_found_and_come_first() {
    let mut s = Scratch::new("beside");
    let beside = s.home.join("Mantel program");
    std::fs::create_dir_all(&beside).unwrap();
    let program = beside.join("mantel-core.exe");
    std::fs::copy(env!("CARGO_BIN_EXE_mantel-core"), &program).unwrap();
    // One of them is in both places. There are no such programs, so nothing is started, and Core says which one it misses.
    for (folder, id, program) in [(&beside, "demo", "new"), (&s.home.join("Mantel"), "demo", "old"), (&s.home.join("Mantel"), "other", "other")] {
        let f = folder.join("modules").join(id);
        std::fs::create_dir_all(&f).unwrap();
        let text = format!(r#"{{"id":"{id}","name":"{id}","version":"1.0.0","protocol":{{"major":1,"minor":0}},"program":"{program}.exe","data_version":1}}"#);
        std::fs::write(f.join("module.json"), text).unwrap();
    }
    let command = || {
        let mut c = Command::new(&program);
        c.env("MANTEL_TEST", "1").env_remove("MANTEL_HOME").env("LOCALAPPDATA", &s.home).env("MANTEL_PIPE", s.pipe.as_str()).stdin(Stdio::null());
        c
    };
    let core = command().stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    while connect(&s.pipe, Duration::from_secs(1)).is_err() {
        assert!(Instant::now() < until, "Core does not listen");
        std::thread::sleep(Duration::from_millis(20));
    }
    let out = command().args(["call", "core/modules.scan"]).output().unwrap();
    assert!(command().arg("quit").status().unwrap().success());
    s.core = Some(core);
    let out = String::from_utf8(out.stdout).unwrap();
    assert_eq!(["new.exe", "old.exe", "other.exe"].map(|v| out.matches(v).count()), [1, 0, 1], "{out}");
}
