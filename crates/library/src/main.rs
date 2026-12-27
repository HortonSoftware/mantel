//! Started by Core. Anything else is a mistake.
use std::process::ExitCode;

fn main() -> ExitCode {
    if std::env::args().len() > 1 {
        eprintln!("mantel-library is started by Core.");
        return ExitCode::from(2);
    }
    match mantel_library::module::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
