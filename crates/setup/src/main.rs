//! `mantel-setup.exe`. Without words it opens its window; with words it does one thing and says how that went.
#![windows_subsystem = "windows"]
use mantel_setup::places::Places;
use mantel_setup::remove::{remove, Also};
use mantel_setup::takeover::{self, App};
use mantel_setup::{files, folder, page, procs, release, repair, Result};
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use windows::Win32::Foundation::{SetHandleInformation, HANDLE_FLAGS, HANDLE_FLAG_INHERIT};
use windows::Win32::System::Console::*;

const HELP: &str = "mantel-setup [words]
  (nothing)                          open the window
  install [folder] [--older]         install the package in a folder, or the one this program lies in
  update [folder] [--older]          the same, or the newest release without a folder
  look                               is there a newer release?
  take smooth|toru ...               take their place; they stay installed
  back [smooth] [toru]               give it back
  remove --yes [--settings] [--files]
                                     remove Mantel, and also its settings, or pictures and recordings
  state                              what is installed
  resume                             put right what was interrupted";

/// Whoever listens may be gone by now, such as the bar that has just been closed.
fn tell(text: &str) {
    let _ = writeln!(std::io::stdout(), "{text}");
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        // SAFETY: no pointers. A program without a console can still write to the one it was started from.
        unsafe {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
            for h in [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
                // What we start stays, and must not keep whoever listens to us waiting.
                if let Ok(h) = GetStdHandle(h) {
                    let _ = SetHandleInformation(h, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0));
                }
            }
        }
    }
    match go(&args) {
        Ok(said) => {
            if !said.is_empty() {
                tell(&said);
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = writeln!(std::io::stderr(), "{e}");
            ExitCode::FAILURE
        }
    }
}

fn go(args: &[String]) -> Result<String> {
    let words: Vec<&str> = args.iter().map(String::as_str).filter(|a| !a.starts_with("--")).collect();
    let flag = |f: &str| args.iter().any(|a| a == f);
    let known = ["--older", "--yes", "--settings", "--files", "--help", "--version"];
    if let Some(a) = args.iter().find(|a| a.starts_with("--") && !known.contains(&a.as_str())) {
        return Err(format!("unknown option: {a}\n{HELP}"));
    }
    if flag("--help") {
        return Ok(HELP.into());
    }
    if flag("--version") {
        return Ok(format!("Mantel Setup {}", env!("CARGO_PKG_VERSION")));
    }
    let p = Places::current()?;
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let first = words.first().copied().unwrap_or_default();
    if first == "look" {
        return Ok(release::look(&p)?.map(|r| r.version).unwrap_or_default());
    }
    if first == "state" {
        let taken: Vec<_> = takeover::taken(&p).iter().map(|a| a.name()).collect();
        let v = folder::installed(&p).map_or("Mantel is not installed.".into(), |v| format!("Mantel {v} is installed."));
        return Ok(if taken.is_empty() { v } else { format!("{v} It has taken the place of {}.", taken.join(" and ")) });
    }
    // Whoever lies in the folder that is to be exchanged cannot do it.
    if procs::under(&p.package()).iter().any(|x| x.id == std::process::id()) {
        if !p.setup().is_file() {
            folder::replace_setup(&p, &p.package())?;
        }
        let line = args.iter().map(|a| format!("\"{a}\"")).collect::<Vec<_>>().join(" ");
        return procs::start(&p, &p.setup(), &line, None).map(|_| String::new());
    }
    let folder_of = |w: Option<&&str>| w.map(|w| std::path::absolute(w).unwrap_or_else(|_| PathBuf::from(w)));
    let beside = me.parent().map(PathBuf::from).unwrap_or_default();
    let apps = || words[1..].iter().map(|w| App::read(w).ok_or(format!("unknown: {w}\n{HELP}"))).collect::<Result<Vec<_>>>();
    if first.is_empty() || first == "remove" && !flag("--yes") {
        return if p.root.is_none() { page::open(p, beside).map(|()| String::new()) } else { Err("A test has no window.".into()) };
    }
    let _one = files::claim(&p)?;
    let before = repair(&p)?;
    before.said.iter().for_each(|s| tell(s));
    if before.removed || first == "resume" {
        return Ok(String::new());
    }
    match first {
        "install" => folder::install(&p, &folder_of(words.get(1)).unwrap_or(beside), flag("--older")),
        "update" => match folder_of(words.get(1)) {
            Some(f) => folder::install(&p, &f, flag("--older")),
            None => release::update(&p),
        },
        "take" => takeover::take(&p, &apps()?),
        "back" => takeover::back(&p, &apps()?),
        "remove" => remove(&p, Also { settings: flag("--settings"), files: flag("--files") }),
        other => Err(format!("unknown: {other}\n{HELP}")),
    }
}
