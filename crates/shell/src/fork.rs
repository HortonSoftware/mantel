//! Where new versions of this fork come from. A program beside it merges what is new in the original, builds and
//! tests that, and leaves the result in a folder. The rest, from the button to going back, is in `update.rs`.
use crate::jobs::{Link, Msg};
use crate::update::Answer;
use smooth_core::fork;
use smooth_core::release::{Release, Version};
use smooth_platform::util::{sha256, thread};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW};

fn root() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join(r"Programs\SmoothFork")
}

/// Takes as long as a build when there is something new. The updater goes on by itself if this copy ends meanwhile.
pub fn look(link: &Link) {
    let link = link.clone();
    thread("fork", move || link.send(Msg::Release(check())));
}
fn check() -> Answer {
    // Only what the updater has built is updated by it: not a build made while working on the code, nor a copy with a folder of its own.
    let (Some(first), None) = (option_env!("SMOOTH_FORK_PYTHON"), std::env::var_os("SMOOTH_HOME")) else { return Answer::Nothing };
    let root = root();
    // The one that ran it last. The one from the build may be gone.
    let python = std::fs::read_to_string(root.join("python.txt")).unwrap_or(first.into());
    let flags = CREATE_NO_WINDOW.0 | CREATE_NEW_PROCESS_GROUP.0 | BELOW_NORMAL_PRIORITY_CLASS.0;
    let mut c = Command::new(python.trim());
    c.args(["-I", "-B"]).arg(root.join("update.py")).arg("auto").current_dir(&root);
    let ended = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(flags).status();
    let Some(s) = status().filter(|_| ended.is_ok_and(|e| e.success())) else {
        return Answer::Stuck("The updater of the fork does not work. See update.log".into(), None);
    };
    match (s.release, s.trouble) {
        (r, Some(t)) if !s.offline => Answer::Stuck(t, r),
        (Some(r), _) if !s.offline || r.version > Version::own() => Answer::Newest(r),
        _ if s.offline => Answer::Silence,
        _ => Answer::Nothing,
    }
}
fn status() -> Option<fork::Status> {
    fork::read(&std::fs::read_to_string(root().join("status.json")).ok()?)
}

/// The build that is there now. It may be a later one than the one the pill has offered.
pub fn latest() -> Option<Release> {
    status()?.release.filter(|r| r.version > Version::own())
}
pub fn bytes(r: &Release) -> Result<Vec<u8>, String> {
    let b = std::fs::read(root().join(r"ready\smooth.exe")).map_err(|e| e.to_string())?;
    if b.len() as u64 != r.size || sha256(&b) != r.sum {
        return Err("The build is not the one that was tested. Look again".into());
    }
    Ok(b)
}
