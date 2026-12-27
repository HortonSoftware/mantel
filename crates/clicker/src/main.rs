//! Started by Core this is the module. With `--mind` it is the helper of a run, see `body`.
use mantel_clicker::{body, module};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => match module::run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        },
        [body::MIND, button] => {
            body::mind_really(button);
            ExitCode::SUCCESS
        }
        _ => ExitCode::from(2),
    }
}
