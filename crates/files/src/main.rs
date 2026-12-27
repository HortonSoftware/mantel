//! Started by Core this is the module. With `--open` it is the helper that opens files for the person, see `out`, and with `--pictures`
//! the one that asks Windows for icons and thumbnails, see `pictures`. With `--work` it does one job to files, see `work`.
use mantel_files::pictures::helper;
use mantel_files::work::engine;
use mantel_files::{module, out};
use std::process::ExitCode;

fn main() -> ExitCode {
    // Before anything else: other people's code is loaded into this one, and it has no window and no Core.
    if helper::asked() {
        helper::run();
    }
    if engine::asked() {
        engine::run();
    }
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
