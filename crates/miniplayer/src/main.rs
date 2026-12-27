//! Started by Core this is the module. Started by a browser, which says for which extension, it passes on what the two say.
use mantel_browser::native;
use mantel_miniplayer::{module, HOST};
use std::process::ExitCode;

fn main() -> ExitCode {
    let first = std::env::args().nth(1);
    let done = match first.as_deref() {
        None => module::run(),
        Some(who) if who == native::origin() => native::relay(&HOST).map_err(Into::into),
        Some(_) => return ExitCode::from(2),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
