//! Where new versions of this fork come from. A program beside it merges what is new in the original, builds and
//! tests that, and leaves the result in a folder. The rest, from the button to going back, is in `update.rs`.
use crate::jobs::{Link, Msg};
use crate::update::Answer;
use smooth_core::fork;
use smooth_core::release::Release;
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
    let (Some(python), None) = (option_env!("SMOOTH_FORK_PYTHON"), std::env::var_os("SMOOTH_HOME")) else { return Answer::Nothing };
    let root = root();
    let flags = CREATE_NO_WINDOW.0 | CREATE_NEW_PROCESS_GROUP.0 | BELOW_NORMAL_PRIORITY_CLASS.0;
    let mut c = Command::new(python);
    c.args(["-I", "-B"]).arg(root.join("update.py")).arg("auto").current_dir(&root);
    if c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(flags).status().is_err() {
        return Answer::Stuck("The updater of the fork does not start".into(), false);
    }
    let Some(s) = std::fs::read_to_string(root.join("status.json")).ok().and_then(|t| fork::read(&t)) else {
        return Answer::Stuck("The updater of the fork has said nothing. See update.log".into(), false);
    };
    match (s.release, s.trouble) {
        (Some(r), _) if r.version > smooth_core::release::Version::own() => Answer::Newest(r),
        _ if s.offline => Answer::Silence,
        (_, Some((t, fresh))) => Answer::Stuck(t, fresh),
        (Some(r), None) => Answer::Newest(r),
        (None, None) => Answer::Nothing,
    }
}

pub fn bytes(r: &Release) -> Result<Vec<u8>, String> {
    let b = std::fs::read(root().join(r"ready\smooth.exe")).map_err(|e| e.to_string())?;
    if b.len() as u64 != r.size || sha256(&b) != r.sum {
        return Err("The build is not the one that was tested. Look again".into());
    }
    Ok(b)
}
