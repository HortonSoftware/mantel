//! Taking Mantel away again. Smooth and Toru come back first.
use crate::files::{delete, delete_folder, note, noted};
use crate::places::Places;
use crate::running::quit_mantel;
use crate::{folder, procs, takeover, Result};
use serde::{Deserialize, Serialize};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;
use windows::Win32::System::Threading::{CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW, PROCESS_CREATION_FLAGS};

const NOTE: &str = "remove.json";
/// What the person has made. Below `data\<module>`.
const THEIRS: [&str; 2] = ["pictures", "videos"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Also {
    /// Settings, notes, lists and what the modules know.
    pub settings: bool,
    pub files: bool,
}

pub fn remove(p: &Places, also: Also) -> Result<String> {
    note(p, NOTE, &also)?;
    p.again(true);
    go(p, also)
}
pub fn pending(p: &Places) -> bool {
    noted::<Also>(p, NOTE).is_some()
}
/// Once it has begun it is brought to its end: half of Mantel is no use to anybody.
pub fn resume(p: &Places) -> Result<Option<String>> {
    noted::<Also>(p, NOTE).map(|a| go(p, a)).transpose()
}

fn go(p: &Places, also: Also) -> Result<String> {
    let mut left = vec![];
    left.extend(takeover::back_all(p).err());
    p.step()?;
    quit_mantel(p)?;
    p.step()?;
    if p.bar().is_file() {
        // Only the bar knows what it has changed for Claude Code, and which files are its own.
        let words = if also.settings { "--forget all" } else { "--forget" };
        if !procs::ask(p, &p.bar(), words, Duration::from_secs(20), &[]).is_ok_and(|s| s.code == 0) {
            left.push("The status line of Claude Code may still name Mantel.".into());
        }
    }
    p.step()?;
    clear(p, also)?;
    folder::erase(p)?;
    let _ = std::fs::remove_dir(p.data());
    p.say("Mantel is removed.");
    p.again(false);
    p.step()?;
    let gone = leave(p);
    left.insert(0, "Mantel is removed.".into());
    left.extend(gone.err().map(|e| format!("Its setup is still there. {e}")));
    Ok(left.join(" "))
}

/// Core and the modules cannot be asked to forget, but what they have lies in places that are known.
fn clear(p: &Places, also: Also) -> Result<()> {
    let data = p.data();
    if also.settings {
        for f in ["core.json", "shortcuts.json", "core.lock"] {
            delete(&data.join(f))?;
        }
        for d in ["settings", "log"] {
            delete_folder(p, &data.join(d))?;
        }
    }
    let modules = std::fs::read_dir(data.join("data")).into_iter().flatten().flatten().map(|e| e.path()).filter(|d| d.is_dir());
    for m in modules {
        for e in std::fs::read_dir(&m).into_iter().flatten().flatten() {
            let theirs = e.path().is_dir() && THEIRS.iter().any(|t| e.file_name().eq_ignore_ascii_case(t));
            if if theirs { also.files } else { also.settings } {
                if e.path().is_dir() {
                    delete_folder(p, &e.path())?
                } else {
                    delete(&e.path())?
                }
            }
        }
        let _ = std::fs::remove_dir(&m);
    }
    let _ = std::fs::remove_dir(data.join("data"));
    Ok(())
}

/// Our own folder. A program that runs cannot be deleted, but it can be moved out of the way, and a command deletes it once it has ended.
fn leave(p: &Places) -> Result<()> {
    let me = procs::of(&p.setup()).into_iter().find(|x| x.id == std::process::id());
    if me.is_some() {
        let to = std::env::temp_dir().join(format!("mantel-setup-gone-{}.exe", std::process::id()));
        if std::fs::rename(p.setup(), &to).is_ok() {
            let line = format!("/D /C for /L %i in (1,1,600) do @if exist \"{0}\" (del /q \"{0}\" 2>nul & ping -n 2 127.0.0.1 >nul)", to.display());
            let shell = Path::new(&std::env::var_os("SystemRoot").unwrap_or_default()).join(r"System32\cmd.exe");
            let go = |flags: PROCESS_CREATION_FLAGS| {
                let mut c = Command::new(&shell);
                c.raw_arg(&line).current_dir(std::env::temp_dir()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(flags.0).spawn()
            };
            let _ = go(CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB).or_else(|_| go(CREATE_NO_WINDOW));
        }
    }
    delete_folder(p, &p.home()).or_else(|e| {
        // Somebody else may be in it, such as a console. An empty one is in nobody's way.
        let empty = std::fs::read_dir(p.home()).is_ok_and(|mut d| d.next().is_none());
        if empty {
            Ok(())
        } else {
            Err(e)
        }
    })
}
