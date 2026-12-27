//! What leaves the module towards the desktop: a file, a folder, a page of Steam. Explorer opens all of them, so that nothing ends
//! together with this module, and whatever Windows asks about files from the internet is asked.
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use windows::Win32::System::Threading::CREATE_BREAKAWAY_FROM_JOB;

#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    Open(PathBuf),
    Folder(PathBuf),
    /// The number of a game: its page in the library.
    Game(u32),
    /// The list of downloads in Steam.
    Steam,
}

/// Says why not, for the person.
pub fn go(out: &Out) -> Result<(), String> {
    let line = match out {
        Out::Open(p) | Out::Folder(p) if !p.is_absolute() || !p.exists() => return Err("The file is not there any more.".into()),
        Out::Open(p) => format!("\"{}\"", p.display()),
        Out::Folder(p) => format!("/select,\"{}\"", p.display()),
        Out::Game(n) => format!("\"steam://nav/games/details/{n}\""),
        Out::Steam => "\"steam://open/downloads\"".into(),
    };
    let done = std::process::Command::new("explorer.exe").raw_arg(line).creation_flags(CREATE_BREAKAWAY_FROM_JOB.0).spawn();
    done.map(drop).map_err(|_| "Windows could not open it.".into())
}
