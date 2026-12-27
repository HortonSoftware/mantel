//! Started by Core this is the module.
use std::process::ExitCode;

fn main() -> ExitCode {
    match mantel_tiling::module::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
