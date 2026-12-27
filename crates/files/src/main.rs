//! Started by Core this is the module. With `--open` it is the helper that opens files for the person, see `out`.
use mantel_files::{module, out};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match &args[..] {
        [] => match module::run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        },
        [word] if word == out::WORD => {
            out::helper(std::io::stdin());
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("mantel-files is started by Core.");
            ExitCode::from(2)
        }
    }
}
