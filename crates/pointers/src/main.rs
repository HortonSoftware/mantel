//! Started by Core this is the module. With `--mind` it is the helper that puts the pointers back if the module dies, see `desk`.
use mantel_pointers::{desk, module};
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
        [desk::MIND] => {
            desk::mind_really();
            ExitCode::SUCCESS
        }
        _ => ExitCode::from(2),
    }
}
